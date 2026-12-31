use std::{path::Path, process::Command};

use serde_json::{Value, json};

use super::{call, invoke, invoke_bytes};

const TOOL: &str = "metadata.form_schema";
const FORM: &str = "document:Sale/form:Card";

fn without_backend(lang: &str) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_eska"));
    command
        .env("ESKA_PROJECT_BINARY", "no-such-component")
        .args(["--lang", lang, "tools"]);
    command
}

#[test]
fn wrapper_localizes_and_rejects_unsupported_or_repeated_sections() {
    for (lang, help) in [("ru", "Вернуть узлы"), ("en", "Return nodes")] {
        let run = |flags: &[&str]| {
            Command::new(env!("CARGO_BIN_EXE_eska"))
                .args(["--lang", lang, "metadata", "form-schema", "--form", FORM])
                .args(flags)
                .output()
                .unwrap()
        };
        let usage = run(&["--help"]);
        assert_eq!(usage.status.code(), Some(0));
        assert_eq!(usage.stderr, b"");
        let text = String::from_utf8(usage.stdout).unwrap();
        assert!(text.contains("--section") && text.contains(help) && text.contains("nodes"));
        let types = if lang == "ru" {
            "Вернуть типы"
        } else {
            "Return types"
        };
        assert!(text.contains("--type-owner <ID>") && text.contains(types));
        for flags in [
            &["--section="][..],
            &["--section", "Nodes"],
            &["--section", "typeOptions"],
            &["--section=nodes", "--section=nodes"],
            &["--type-owner="],
            &["--type-owner=catalog:Goods", "--section=nodes"],
            &["--type-owner=catalog:Goods", "--type-owner=document:Sale"],
        ] {
            let reply = run(flags);
            assert_eq!(reply.status.code(), Some(2));
            assert_eq!(reply.stdout, b"");
            assert_ne!(reply.stderr, b"");
        }
    }
}

#[test]
fn only_form_schema_advertises_nodes_and_owner_type_projections() {
    let list = |lang| invoke(without_backend(lang).arg("list"), None, true);
    let en = list("en");
    assert_eq!(en, list("ru"));
    // Preserve the existing catalogue budget and independently bound the new
    // comparison descriptor; adding one tool must not inflate legacy schemas.
    let mut legacy_catalog = en.clone();
    let legacy_tools = legacy_catalog["result"]["tools"].as_array_mut().unwrap();
    let comparison = legacy_tools
        .iter()
        .position(|tool| tool["name"] == "metadata.spreadsheet_compare")
        .unwrap();
    let comparison = legacy_tools.remove(comparison);
    assert!(serde_json::to_vec(&legacy_catalog).unwrap().len() < 104 * 1024);
    assert!(serde_json::to_vec(&comparison).unwrap().len() < 3 * 1024);
    assert!(serde_json::to_vec(&en).unwrap().len() < 107 * 1024);
    let tools = en["result"]["tools"].as_array().unwrap();
    let form = tools.iter().find(|tool| tool["name"] == TOOL).unwrap();
    for tool in tools {
        let selected = tool["name"] == TOOL;
        assert_eq!(tool.get("projection").is_some(), selected);
        assert_eq!(
            tool["inputSchema"]["properties"].get("sections").is_some(),
            selected
        );
        assert_eq!(
            tool["inputSchema"]["properties"]
                .get("typeOwnerId")
                .is_some(),
            selected
        );
    }
    assert_eq!(form["effect"], "read");
    assert_eq!(form["requiresAllowWrite"], false);
    assert_eq!(form.get("inputSchemaFrom"), Some(&Value::Null));
    assert_eq!(form["inputSchema"]["required"], json!(["formId"]));
    assert_eq!(form["inputSchema"]["additionalProperties"], false);
    assert_eq!(
        form["inputSchema"]["properties"]["sections"],
        json!({"type":"array","minItems":1,"maxItems":1,"uniqueItems":true,
            "items":{"type":"string","enum":["nodes"]}})
    );
    let projection = &form["projection"];
    assert_eq!(projection["version"], 1);
    assert_eq!(projection["purpose"], "verify");
    assert_eq!(projection["default"], "full");
    assert_eq!(projection["writableIsAuthorization"], false);
    let source = &projection["catalogsFrom"];
    assert_eq!(source["tool"], TOOL);
    assert_eq!(source["copyIfPresent"], json!(["project", "formId"]));
    assert_eq!(source["omit"], json!(["sections", "typeOwnerId"]));
    let types = &projection["typeOptionsFrom"];
    assert_eq!(types["tool"], TOOL);
    assert_eq!(types["field"], "typeOwnerId");
    assert_eq!(types["pointer"], "/result/typeOptions/choices");
    assert_eq!(types["ownerFrom"]["tool"], "metadata.list");
    assert_eq!(types["ownerFrom"]["pointer"], "/result/objects");
    assert_eq!(types["ownerFrom"]["itemPointer"], "/id/objectId");
    assert_eq!(types["ownerFrom"]["kinds"], json!(["catalog", "document"]));
    assert_eq!(types["automaticRetry"], false);
    assert_eq!(
        types["editRequestSchemaFrom"]["tool"],
        "metadata.object_schema"
    );
    assert_eq!(
        form["inputSchema"]["not"]["required"],
        json!(["sections", "typeOwnerId"])
    );
    let schema = &form["outputSchema"];
    assert_eq!(
        schema["$schema"],
        "https://json-schema.org/draft/2020-12/schema"
    );
    let result = &schema["properties"]["result"];
    assert_eq!(
        result["oneOf"][1]["properties"]["projection"]["const"],
        json!({"version":1,"sections":["nodes"]})
    );
    assert_eq!(result["oneOf"][1]["maxProperties"], 8);
    assert_eq!(result["oneOf"][2]["maxProperties"], 8);
    let types = &result["oneOf"][2]["properties"];
    assert_eq!(
        types["projection"]["properties"]["sections"]["const"],
        json!(["typeOptions"])
    );
    assert_eq!(
        types["projection"]["properties"]["typeOwnerId"],
        form["inputSchema"]["properties"]["typeOwnerId"]
    );
    let catalogs = result["oneOf"][0]["required"].as_array().unwrap();
    assert_eq!(catalogs.len(), 7);
    assert!(catalogs.contains(&json!("nodes")));
    let pointers = catalogs
        .iter()
        .filter(|key| **key != "nodes")
        .map(|key| format!("/result/{}", key.as_str().unwrap()))
        .collect::<Vec<_>>();
    assert_eq!(source["pointers"], json!(pointers));
}

#[test]
fn type_owner_is_explicit_and_exclusive_before_resolving_the_component() {
    for lang in ["ru", "en"] {
        let reject = |tool: &str, input: Value| {
            invoke(
                without_backend(lang).args(["call", tool]),
                Some(&input),
                false,
            )
        };
        for owner in [
            Value::Null,
            json!([]),
            json!(false),
            json!(""),
            json!("--allow-write"),
            json!("catalog:"),
            json!("Catalog:Goods"),
            json!("enum:Goods"),
            json!("catalog:Goods/form:Main"),
            json!("catalog:X\\Y"),
            json!("document:A:B"),
            json!("catalog:Go\u{0}ods"),
        ] {
            let reply = reject(TOOL, json!({"formId":FORM,"typeOwnerId":owner}));
            assert_eq!(reply["error"]["kind"], "invalid_field");
            assert_eq!(reply["error"]["details"]["field"], "typeOwnerId");
        }
        let conflict = reject(
            TOOL,
            json!({"formId":FORM,"typeOwnerId":"catalog:Goods","sections":["nodes"]}),
        );
        assert_eq!(conflict["error"]["details"]["conflictsWith"], "sections");
        for (tool, input, kind, field) in [
            (
                TOOL,
                json!({"typeOwnerId":"document:Sale"}),
                "missing_field",
                "formId",
            ),
            (
                "metadata.form_preview",
                json!({"typeOwnerId":"document:Sale"}),
                "unknown_field",
                "typeOwnerId",
            ),
        ] {
            let reply = reject(tool, input);
            assert_eq!(reply["error"]["kind"], kind);
            assert_eq!(reply["error"]["details"]["field"], field);
        }
    }
}

#[test]
fn selectors_are_checked_before_resolving_the_component() {
    let list = invoke(without_backend("en").arg("list"), None, true);
    let schema = list["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|tool| tool["name"] == TOOL)
        .unwrap();
    let expected = &schema["inputSchema"]["properties"]["sections"];
    for lang in ["ru", "en"] {
        let reject = |tool: &str, input: Value| {
            invoke(
                without_backend(lang).args(["call", tool]),
                Some(&input),
                false,
            )
        };
        for sections in [
            json!([]),
            Value::Null,
            json!({}),
            json!("nodes"),
            json!(0),
            json!(false),
            json!([""]),
            json!(["Nodes"]),
            json!(["nodes", "nodes"]),
            json!(["nodes", "other"]),
            json!(["typeOptions"]),
            json!(["*"]),
            json!([false]),
            json!([["nodes"]]),
            json!(["--allow-write"]),
            json!(["nodes\u{0}"]),
            json!(["/result/nodes"]),
        ] {
            let reply = reject(TOOL, json!({"formId":FORM,"sections":sections}));
            assert_eq!(
                reply["error"],
                json!({"kind":"invalid_field",
                "details":{"field":"sections","expected":expected}})
            );
        }
        for (tool, input, kind, field) in [
            (
                TOOL,
                json!({"sections":["nodes"]}),
                "missing_field",
                "formId",
            ),
            (TOOL, json!({"formId":""}), "invalid_field", "formId"),
            (
                TOOL,
                json!({"formId":FORM,"project":"\u{0}"}),
                "invalid_field",
                "project",
            ),
            (
                TOOL,
                json!({"formId":FORM,"snapshot":"stale"}),
                "unknown_field",
                "snapshot",
            ),
            (
                TOOL,
                json!({"formId":FORM,"writable":true}),
                "unknown_field",
                "writable",
            ),
            (
                "metadata.form_preview",
                json!({"sections":["nodes"]}),
                "unknown_field",
                "sections",
            ),
        ] {
            let reply = reject(tool, input);
            assert_eq!(reply["error"]["kind"], kind);
            assert_eq!(reply["error"]["details"]["field"], field);
        }
        for bytes in [
            r#"{"formId":"a","formId":"b"}"#,
            r#" {"formId":"a","sections":[],"\u0073ections":["nodes"]}"#,
            r#"{"formId":"a","typeOwnerId":"catalog:A","\u0074ypeOwnerId":"catalog:B"}"#,
            r#"{"formId":"a"}{}"#,
        ] {
            let reply = invoke_bytes(
                without_backend(lang).args(["call", TOOL]),
                Some(bytes.as_bytes()),
                false,
            );
            assert_eq!(reply["error"]["kind"], "invalid_json");
        }
    }
}

pub fn check_read(root: &Path, form: &str, full: &Value) -> Value {
    assert!(full.get("projection").is_none());
    for key in [
        "elementKinds",
        "definitionKinds",
        "propertyCaptions",
        "choiceCaptions",
        "requestSchemas",
        "typeOptions",
    ] {
        assert!(full.get(key).is_some(), "{key}");
    }
    let mut expected = json!({"projection":{"version":1,"sections":["nodes"]}});
    for key in [
        "schemaVersion",
        "form",
        "path",
        "snapshot",
        "xmlContext",
        "writable",
        "nodes",
    ] {
        expected[key] = full.get(key).unwrap().clone();
    }
    let envelope = json!({"schema_version":1,"result":expected});
    let read = |lang: &str| {
        call(
            root,
            &["call", TOOL, "--lang", lang],
            Some(&json!({"formId":form,"sections":["nodes"]})),
            true,
        )
    };
    let reply = read("ru");
    assert_eq!(reply, envelope);
    assert_eq!(read("en"), reply);
    for lang in ["ru", "en"] {
        let mut command = Command::new(env!("CARGO_BIN_EXE_eska"));
        command.arg("--project-dir").arg(root).args([
            "--lang",
            lang,
            "metadata",
            "form-schema",
            "--form",
            form,
            "--section",
            "nodes",
        ]);
        assert_eq!(invoke(&mut command, None, true), envelope);
    }
    reply
}

pub fn form_change(full: &Value) -> Value {
    let choice = full["typeOptions"]["choices"]
        .as_array()
        .unwrap()
        .iter()
        .find(|choice| choice["key"]["name"] == "CatalogRef.Товары")
        .unwrap();
    let ns = "http://v8.1c.ru/8.3/xcf/logform";
    let reference = json!({
        "key":{"name":"Type","namespace":"http://v8.1c.ru/8.1/data/core"},"qualifiers":[],
        "value":{"QualifiedText":{"key":choice["key"],"text":"cfg:CatalogRef.Товары"}}
    });
    let attribute = json!({
        "kind":"addDefinition","section":"attribute","name":"ТоварДляПодбора",
        "properties":[{"key":{"name":"Type","namespace":ns},
            "qualifiers":[],"value":{"Record":[reference]}}]
    });
    let field = json!({
        "kind":"addElement","parent":{"kind":"root"},
        "element":{"kind":"InputField","name":"ПолеТоварДляПодбора","properties":[{
            "key":{"name":"DataPath","namespace":ns},"qualifiers":[],"value":{"Text":"ТоварДляПодбора"}
        }]}
    });
    json!({"request":{"schemaVersion":1,"request":{
        "form":full["form"],"snapshot":full["snapshot"],
        "operations":[attribute,field,{"kind":"addElement","parent":{"kind":"root"},
            "element":{"kind":"UsualGroup","name":"Основное"}}]
    }}})
}

pub fn check_applied(root: &Path, form: &str, path: &Path, preview: &Value, applied: &Value) {
    let before = std::fs::read(path).unwrap();
    let mut missing = json!({"formId":format!("{form}Missing")});
    let error = call(root, &["call", TOOL], Some(&missing), false);
    assert_eq!(error["error"]["kind"], "unknown_object");
    missing["sections"] = json!(["nodes"]);
    assert_eq!(call(root, &["call", TOOL], Some(&missing), false), error);
    let full = call(root, &["call", TOOL], Some(&json!({"formId":form})), true);
    let reply = check_read(root, form, &full["result"]);
    let result = &reply["result"];
    assert_eq!(result["snapshot"], applied["result"]["snapshot"]);
    let ids = &applied["result"]["assignedIds"];
    assert_eq!(ids, &preview["result"]["assignedIds"]);
    let nodes = result["nodes"].as_array().unwrap();
    let locate = |index: usize| {
        nodes
            .iter()
            .find(|node| node["target"] == ids[index]["target"])
            .unwrap()
    };
    let attribute = locate(0);
    assert_eq!(attribute["name"], "ТоварДляПодбора");
    assert_eq!(attribute["renameAttribute"], true);
    let reference = &attribute["properties"][0]["property"]["value"]["Record"][0]["value"];
    assert_eq!(
        reference["QualifiedText"]["key"]["name"],
        "CatalogRef.Товары"
    );
    let field = locate(1);
    assert_eq!(field["name"], "ПолеТоварДляПодбора");
    assert!(field["tableParts"].is_array());
    let binding = &field["properties"][0]["property"];
    assert_eq!(binding["key"]["name"], "DataPath");
    assert_eq!(binding["value"]["Text"], attribute["name"]);
    for (plan, kind) in [
        (&reply, "object_input_invalid"),
        (preview, "property_conflict"),
    ] {
        let rejected = call(
            root,
            &["call", "metadata.form_apply", "--allow-write"],
            Some(&json!({"plan":plan})),
            false,
        );
        assert_eq!(rejected["error"]["kind"], kind);
        assert_eq!(std::fs::read(path).unwrap(), before);
    }
}

#[cfg(unix)]
mod backend {
    use super::{Command, FORM, TOOL, Value, invoke, json};
    use crate::support::TestDir;
    use std::{fs, os::unix::fs::PermissionsExt};

    fn stub() -> (TestDir, Command) {
        let dir = TestDir::new();
        let script = dir.0.join("component");
        fs::write(
            &script,
            r#"#!/bin/sh
printf '%s\n' "$@" >>args
cat >input
cat stderr >&2
cat stdout
exit "$STATUS"
"#,
        )
        .unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o700)).unwrap();
        fs::write(dir.0.join("stderr"), []).unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_eska"));
        command
            .current_dir(&dir.0)
            .env("ESKA_PROJECT_BINARY", script)
            .env("STATUS", "0")
            .args(["tools", "call", TOOL]);
        (dir, command)
    }

    fn request() -> Value {
        json!({"project":"--help","formId":FORM,"sections":["nodes"]})
    }

    fn projected() -> Value {
        json!({"schema_version":1,"result":{
            "schemaVersion":1,"form":FORM,"path":{"encoding":"utf-8","value":"Forms/Card/Ext/Form.xml"},
            "snapshot":"a".repeat(64),"writable":false,"xmlContext":{"targetKind":"formPayload"},
            "projection":{"version":1,"sections":["nodes"]},
            "nodes":[{"kind":"Form","target":{"kind":"root"},
                "properties":[{"property":{},"writable":false,"reason":"unverified_property"}]}]
        }})
    }

    #[test]
    fn only_the_requested_fixed_flag_is_forwarded_and_errors_are_preserved() {
        let (dir, mut command) = stub();
        let mut empty = projected();
        empty["result"]["nodes"] = json!([]);
        let stdout = dir.0.join("stdout");
        fs::write(&stdout, empty.to_string()).unwrap();
        assert_eq!(invoke(&mut command, Some(&request()), true), empty);
        assert_eq!(fs::read(dir.0.join("input")).unwrap(), b"");
        let args = dir.0.join("args");
        let base = format!(
            "--project-dir=.\nmetadata\nform-schema\n--format=json\n--project=--help\n--form={FORM}\n"
        );
        assert_eq!(
            fs::read_to_string(&args).unwrap(),
            format!("{base}--section=nodes\n")
        );
        let error = json!({"schema_version":1,"error":{"kind":"unknown_object","details":{}}});
        fs::write(stdout, error.to_string()).unwrap();
        command.env("STATUS", "1");
        for input in [request(), json!({"project":"--help","formId":FORM})] {
            fs::write(&args, []).unwrap();
            assert_eq!(invoke(&mut command, Some(&input), false), error);
            let suffix = if input.get("sections").is_some() {
                "--section=nodes\n"
            } else {
                ""
            };
            assert_eq!(
                fs::read_to_string(&args).unwrap(),
                format!("{base}{suffix}")
            );
        }
    }

    #[test]
    fn old_component_rejects_the_type_selector_once_without_a_full_retry() {
        let (dir, mut command) = stub();
        let input = json!({"project":"Demo","formId":FORM,"typeOwnerId":"catalog:Goods"});
        fs::write(dir.0.join("stdout"), []).unwrap();
        fs::write(dir.0.join("stderr"), "unexpected argument '--type-owner'").unwrap();
        let response = invoke(command.env("STATUS", "2"), Some(&input), false);
        let error = &response["error"];
        assert_eq!(error["kind"], "component_incompatible");
        assert_eq!(error["details"]["reason"], "unsupported_option");
        assert_eq!(error["details"]["writeOutcomeUnknown"], false);
        assert_eq!(fs::read(dir.0.join("input")).unwrap(), b"");
        assert_eq!(
            fs::read_to_string(dir.0.join("args")).unwrap(),
            format!(
                "--project-dir=.\nmetadata\nform-schema\n--format=json\n--project=Demo\n--form={FORM}\n--type-owner=catalog:Goods\n"
            )
        );
    }

    #[test]
    fn only_a_complete_response_for_the_requested_form_and_type_owner_is_accepted() {
        let project = crate::card_form_fixture();
        let input = json!({"formId":FORM,"typeOwnerId":"document:Sale"});
        let reply = crate::call(&project.0, &["call", TOOL], Some(&input), true);
        let (dir, mut command) = stub();
        let stdout = dir.0.join("stdout");
        let args = dir.0.join("args");
        fs::write(&stdout, reply.to_string()).unwrap();
        assert_eq!(invoke(&mut command, Some(&input), true), reply);
        let mut reject = |body: &[u8], kind: &str| {
            fs::write(&stdout, body).unwrap();
            fs::write(&args, []).unwrap();
            let response = invoke(&mut command, Some(&input), false);
            assert_eq!(response["error"]["kind"], kind);
            assert_eq!(response["error"]["details"]["writeOutcomeUnknown"], false);
            assert_eq!(fs::read_to_string(&args).unwrap().lines().count(), 6);
        };
        let invalid = "invalid_backend_response";
        reject(projected().to_string().as_bytes(), invalid);
        let full = crate::call(
            &project.0,
            &["call", TOOL],
            Some(&json!({"formId":FORM})),
            true,
        );
        reject(full.to_string().as_bytes(), invalid);
        let mut reordered = reply.clone();
        let choices = reordered["result"]["typeOptions"]["choices"]
            .as_array_mut()
            .unwrap();
        choices.swap(0, 1);
        reject(reordered.to_string().as_bytes(), invalid);
        let mut incomplete = reply.clone();
        incomplete["result"]["typeOptions"]["choices"]
            .as_array_mut()
            .unwrap()
            .truncate(1);
        reject(incomplete.to_string().as_bytes(), invalid);
        for (pointer, value) in [
            ("/result/form", json!("document:Sale/form:Other")),
            ("/result/projection/typeOwnerId", json!("document:Other")),
            ("/result/projection/sections", json!(["nodes"])),
            ("/result/snapshot", Value::Null),
            ("/result/xmlContext/formDescriptorXml", json!({})),
            ("/result/writable", json!(1)),
            ("/result/typeOptions/choices", json!([])),
            (
                "/result/typeOptions/choices/0/key/name",
                json!("DocumentRef.Other"),
            ),
            (
                "/result/typeOptions/choices/0/key/namespace",
                json!("urn:wrong"),
            ),
            ("/result/typeOptions/choices/0/member", json!("TypeSet")),
            (
                "/result/typeOptions/choices/0/metadataKind",
                json!("catalog"),
            ),
            ("/result/typeOptions/choices/0/caption/ru-RU", Value::Null),
            ("/result/typeOptions/choices/0/caption/en-US", json!("")),
            ("/result/typeOptions/qualifiers", json!([])),
            ("/result/typeOptions/limits", Value::Null),
        ] {
            let mut wrong = reply.clone();
            *wrong.pointer_mut(pointer).unwrap() = value;
            reject(wrong.to_string().as_bytes(), invalid);
        }
        let duplicated = reply.to_string().replacen(
            r#""typeOwnerId":"#,
            r#""typeOwnerId":"document:Other","typeOwnerId":"#,
            1,
        );
        reject(duplicated.as_bytes(), invalid);
        let mut huge = serde_json::to_vec(&reply).unwrap();
        huge.resize(8 * 1024 * 1024 + 1, b' ');
        reject(&huge, "component_output_too_large");
    }

    #[test]
    fn malformed_or_mismatched_success_is_never_retried_or_treated_as_a_projection() {
        let (dir, mut command) = stub();
        let mut reject = |body: &str, status: &str| {
            fs::write(dir.0.join("stdout"), body).unwrap();
            let args = dir.0.join("args");
            fs::write(&args, []).unwrap();
            let reply = invoke(command.env("STATUS", status), Some(&request()), false);
            assert_eq!(
                reply["error"],
                json!({"kind":"invalid_backend_response",
                "details":{"writeOutcomeUnknown":false}})
            );
            assert_eq!(fs::read_to_string(args).unwrap().lines().count(), 7);
        };
        reject("unsupported option", "2");
        reject("{", "0");
        reject(&projected().to_string(), "1");
        for key in projected()["result"].as_object().unwrap().keys() {
            let mut reply = projected();
            reply["result"].as_object_mut().unwrap().remove(key);
            reject(&reply.to_string(), "0");
        }
        for (pointer, invalid) in [
            ("/schema_version", json!(2)),
            ("/result/schemaVersion", json!(2)),
            ("/result/form", json!("other")),
            ("/result/projection/version", json!(2)),
            ("/result/projection/sections", json!(["nodes", "nodes"])),
            ("/result/path/value", json!("")),
            ("/result/path/value", json!("../Ext/Form.xml")),
            ("/result/path/encoding", json!("lossy")),
            ("/result/path/encoding", json!("percent")),
            ("/result/snapshot", json!("A".repeat(64))),
            ("/result/snapshot", json!("a".repeat(63))),
            ("/result/xmlContext/targetKind", json!("objectDescriptor")),
            ("/result/writable", json!("true")),
            ("/result/nodes", Value::Null),
            ("/result/nodes/0/target/kind", json!("")),
            ("/result/nodes/0/kind", Value::Null),
            ("/result/nodes/0/properties", json!({})),
            ("/result/nodes/0/properties/0/property", Value::Null),
            ("/result/nodes/0/properties/0/writable", json!(true)),
            ("/result/nodes/0/properties/0/writable", Value::Null),
        ] {
            let mut reply = projected();
            *reply.pointer_mut(pointer).unwrap() = invalid;
            reject(&reply.to_string(), "0");
        }
        let mut reply = projected();
        reply["error"] = json!({"kind":"unknown_object"});
        reject(&reply.to_string(), "0");
        let mut reply = projected();
        reply["result"]["typeOptions"] = json!({});
        reject(&reply.to_string(), "0");
        reply["result"]
            .as_object_mut()
            .unwrap()
            .remove("projection");
        reject(&reply.to_string(), "0");
    }

    #[test]
    #[ignore = "exercises the full 120 second component timeout"]
    fn projection_timeout_is_a_read_failure() {
        let (dir, mut command) = stub();
        fs::write(dir.0.join("component"), "#!/bin/sh\nexec sleep 180\n").unwrap();
        let reply = invoke(&mut command, Some(&request()), false);
        assert_eq!(reply["error"]["kind"], "component_timeout");
        assert_eq!(reply["error"]["details"]["writeOutcomeUnknown"], false);
    }

    #[test]
    fn projection_keeps_the_same_limit_on_each_component_stream() {
        const LIMIT: usize = 8 * 1024 * 1024;
        let (dir, mut command) = stub();
        let mut bytes = serde_json::to_vec(&projected()).unwrap();
        bytes.resize(LIMIT, b' ');
        fs::write(dir.0.join("stdout"), &bytes).unwrap();
        fs::write(dir.0.join("stderr"), vec![b' '; LIMIT]).unwrap();
        assert_eq!(invoke(&mut command, Some(&request()), true), projected());
        bytes.push(b' ');
        for stream in ["stdout", "stderr"] {
            fs::write(dir.0.join(stream), &bytes).unwrap();
            let reply = invoke(&mut command, Some(&request()), false);
            assert_eq!(reply["error"]["kind"], "component_output_too_large");
            assert_eq!(reply["error"]["details"]["writeOutcomeUnknown"], false);
            fs::write(dir.0.join(stream), &bytes[..LIMIT]).unwrap();
        }
    }
}
