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
        for flags in [
            &["--section="][..],
            &["--section", "Nodes"],
            &["--section", "typeOptions"],
            &["--section=nodes", "--section=nodes"],
        ] {
            let reply = run(flags);
            assert_eq!(reply.status.code(), Some(2));
            assert_eq!(reply.stdout, b"");
            assert_ne!(reply.stderr, b"");
        }
    }
}

#[test]
fn only_form_schema_advertises_a_verification_projection() {
    let list = |lang| invoke(without_backend(lang).arg("list"), None, true);
    let en = list("en");
    assert_eq!(en, list("ru"));
    let tools = en["result"]["tools"].as_array().unwrap();
    let form = tools.iter().find(|tool| tool["name"] == TOOL).unwrap();
    for tool in tools {
        let selected = tool["name"] == TOOL;
        assert_eq!(tool.get("projection").is_some(), selected);
        assert_eq!(
            tool["inputSchema"]["properties"].get("sections").is_some(),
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
    assert_eq!(source["omit"], json!(["sections"]));
    let schema = &form["outputSchema"];
    assert_eq!(
        schema["$schema"],
        "https://json-schema.org/draft/2020-12/schema"
    );
    let result = &schema["properties"]["result"];
    assert_eq!(
        result["properties"]["projection"]["const"],
        json!({"version":1,"sections":["nodes"]})
    );
    assert_eq!(result["oneOf"][1]["maxProperties"], 8);
    let catalogs = result["oneOf"][0]["required"].as_array().unwrap();
    assert_eq!(catalogs.len(), 6);
    let pointers = catalogs
        .iter()
        .map(|key| format!("/result/{}", key.as_str().unwrap()))
        .collect::<Vec<_>>();
    assert_eq!(source["pointers"], json!(pointers));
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
