use std::{fs, path::Path};

use serde_json::{Value, json};

use super::{apply_form_plan, call, card_form_fixture, property_sample};
use crate::support::TestDir;

const FORM: &str = "document:Sale/form:Card";
const XML: &str = "src/Documents/Sale/Forms/Card/Ext/Form.xml";
const MODULE: &str = "src/Documents/Sale/Forms/Card/Ext/Form/Module.bsl";
const EMPTY: &str =
    "<Form xmlns='http://v8.1c.ru/8.3/xcf/logform' version='2.20'><ChildItems/></Form>";
const HANDLER: &str = "PrepareSpecialCard";

fn fixture() -> TestDir {
    let dir = card_form_fixture();
    fs::write(dir.0.join(XML), EMPTY).unwrap();
    fs::create_dir_all(dir.0.join(MODULE).parent().unwrap()).unwrap();
    dir
}

fn schema(root: &Path, lang: &str) -> Value {
    call(
        root,
        &["call", "metadata.form_schema", "--lang", lang],
        Some(&json!({"formId":FORM})),
        true,
    )
}

fn event(name: &str, handler: Option<&str>) -> Value {
    json!({"kind":"setEvent","target":{"kind":"root"},"event":name,"handler":handler})
}

fn preview(root: &Path, operation: &Value) -> Value {
    let read = schema(root, "en");
    let request = json!({"request":{"schemaVersion":1,"request":{
        "form":FORM,"snapshot":read["result"]["snapshot"],"operations":[operation]
    }}});
    let before = property_sample::files(root);
    let en = call(
        root,
        &["call", "metadata.form_preview", "--lang", "en"],
        Some(&request),
        true,
    );
    assert_eq!(
        call(
            root,
            &["call", "metadata.form_preview", "--lang", "ru"],
            Some(&request),
            true,
        ),
        en
    );
    assert_eq!(property_sample::files(root), before);
    en
}

fn checked_event(name: &str) -> Value {
    let mut operation = event(name, Some(HANDLER));
    operation["requireExisting"] = json!(true);
    operation
}

#[test]
fn form_edit_help_explains_removal_and_the_explicit_bsl_check() {
    for (lang, removal) in [("ru", "снимает"), ("en", "remove")] {
        let help = std::process::Command::new(env!("CARGO_BIN_EXE_eska"))
            .args(["--lang", lang, "metadata", "form-edit", "--help"])
            .output()
            .unwrap();
        assert_eq!(help.status.code(), Some(0));
        assert_eq!(help.stderr, b"");
        let text = String::from_utf8(help.stdout).unwrap();
        for word in [
            "setEvent",
            "handler",
            "null",
            removal,
            "requireExisting",
            "BSL",
        ] {
            assert!(text.contains(word), "{text}");
        }
    }
}

#[test]
fn strict_previews_report_the_same_errors_in_both_languages() {
    let dir = fixture();
    let root = &dir.0;
    let read = schema(root, "en");
    let snapshot = &read["result"]["snapshot"];
    let reject = |operation: &Value, field: &str, reason: &str| {
        let request = json!({"request":{"schemaVersion":1,"request":{
            "form":FORM,"snapshot":snapshot,"operations":[operation]
        }}});
        let before = property_sample::files(root);
        for lang in ["ru", "en"] {
            let error = call(
                root,
                &["call", "metadata.form_preview", "--lang", lang],
                Some(&request),
                false,
            );
            assert_eq!(error["error"]["kind"], "form_invalid");
            assert_eq!(error["error"]["details"]["field"], field);
            assert_eq!(error["error"]["details"]["reason"], reason);
            assert_eq!(property_sample::files(root), before);
        }
    };
    let mut op = checked_event("OnOpen");
    reject(&op, "module", "missing_module");
    fs::write(
        root.join(MODULE),
        format!("&AtServer\nProcedure {HANDLER}(Cancel)\nEndProcedure\n"),
    )
    .unwrap();
    reject(&op, "handler", "wrong_handler_context");
    reject(&checked_event("Unknown"), "event", "unknown_event");
    op["handler"] = Value::Null;
    reject(&op, "handler", "handler_required");
    op.as_object_mut().unwrap().remove("handler");
    reject(&op, "handler", "handler_required");
}

#[test]
fn existing_root_handlers_use_the_published_contract_and_only_write_xml() {
    let dir = fixture();
    let root = &dir.0;
    let en = schema(root, "en");
    let ru = schema(root, "ru");
    let contract = &en["result"]["requestSchemas"]["form-edit"];
    assert_eq!(contract, &ru["result"]["requestSchemas"]["form-edit"]);
    let variant = contract["$defs"]["formOperation"]["oneOf"]
        .as_array()
        .unwrap()
        .iter()
        .find(|op| op["properties"]["kind"]["const"] == "setEvent")
        .unwrap();
    assert_eq!(
        variant["properties"]["requireExisting"],
        json!({"type":"boolean","default":false})
    );
    assert!(
        !variant["required"]
            .as_array()
            .unwrap()
            .contains(&json!("requireExisting"))
    );
    for (name, module) in [
        (
            "OnOpen",
            format!("&НаКлиенте\nПроцедура {HANDLER}(Отказ)\nКонецПроцедуры\n"),
        ),
        (
            "OnCreateAtServer",
            format!("&AtServer\nProcedure {HANDLER}(Cancel, StandardProcessing)\nEndProcedure\n"),
        ),
    ] {
        fs::write(root.join(XML), EMPTY).unwrap();
        fs::write(root.join(MODULE), &module).unwrap();
        let plan = preview(root, &checked_event(name));
        assert_eq!(plan["result"]["changed"], true);
        assert_eq!(
            plan["result"]["prepared"]["request"]["operations"][0]["requireExisting"],
            true
        );
        let inputs = plan["result"]["inputs"].as_array().unwrap();
        assert_eq!(inputs.len(), 2);
        for path in [XML, MODULE] {
            let relative = Path::new(path).strip_prefix("src").unwrap();
            assert!(inputs.iter().any(|input| input["encoding"] == "utf-8"
                && Path::new(input["value"].as_str().unwrap()) == relative));
        }
        let before = property_sample::files(&root.join("src"));
        let applied = apply_form_plan(root, &plan, "en", true);
        assert_eq!(applied["result"]["changed"], true);
        assert_eq!(
            applied["result"]["snapshot"],
            plan["result"]["prepared"]["expectedOutputSnapshot"]
        );
        let after = property_sample::files(&root.join("src"));
        assert_eq!(before.len(), after.len());
        for ((path, bytes), (after_path, after_bytes)) in before.iter().zip(&after) {
            assert_eq!(path, after_path);
            if path != Path::new(XML).strip_prefix("src").unwrap() {
                assert_eq!(bytes, after_bytes, "{}", path.display());
            }
        }
        let xml = fs::read_to_string(root.join(XML)).unwrap();
        let document = roxmltree::Document::parse(&xml).unwrap();
        let binding = document
            .descendants()
            .find(|node| node.has_tag_name(("http://v8.1c.ru/8.3/xcf/logform", "Event")))
            .unwrap();
        assert_eq!(binding.attribute("name"), Some(name));
        assert_eq!(binding.text(), Some(HANDLER));
        assert_eq!(fs::read(root.join(MODULE)).unwrap(), module.as_bytes());
    }
}

#[test]
fn reviewed_handler_dependency_conflicts_even_when_only_a_comment_changes() {
    let dir = fixture();
    let root = &dir.0;
    let module = format!("&AtClient\nProcedure {HANDLER}(Cancel)\nEndProcedure\n");
    fs::write(root.join(MODULE), &module).unwrap();
    let plan = preview(root, &checked_event("OnOpen"));
    let mut downgraded = plan.clone();
    downgraded["result"]["prepared"]["request"]["operations"][0]
        .as_object_mut()
        .unwrap()
        .remove("requireExisting");
    let before = property_sample::files(root);
    let rejected = apply_form_plan(root, &downgraded, "en", false);
    assert_eq!(rejected["error"]["kind"], "property_conflict");
    assert_eq!(property_sample::files(root), before);
    for stale in [
        module.replace(HANDLER, "RenamedHandler"),
        String::new(),
        format!("{module}// comment changed after review\n"),
    ] {
        fs::write(root.join(MODULE), stale).unwrap();
        assert_eq!(fs::read(root.join(XML)).unwrap(), EMPTY.as_bytes());
        let before = property_sample::files(root);
        for lang in ["ru", "en"] {
            let rejected = apply_form_plan(root, &plan, lang, false);
            assert_eq!(rejected["error"]["kind"], "property_conflict");
            assert_eq!(property_sample::files(root), before);
        }
    }
}

#[test]
fn legacy_false_removal_and_properties_do_not_read_the_form_module() {
    let dir = fixture();
    let root = &dir.0;
    fs::write(root.join(MODULE), [0xff, 0xfe, 0xff]).unwrap();
    let mut explicit_false = event("OnOpen", Some("UnverifiedHandler"));
    explicit_false["requireExisting"] = json!(false);
    let mut legacy = None;
    for operation in [event("OnOpen", Some("UnverifiedHandler")), explicit_false] {
        fs::write(root.join(XML), EMPTY).unwrap();
        let plan = preview(root, &operation);
        if let Some(expected) = &legacy {
            assert_eq!(&plan, expected);
        } else {
            legacy = Some(plan.clone());
        }
        assert!(
            plan["result"]["prepared"]["request"]["operations"][0]
                .get("requireExisting")
                .is_none()
        );
        assert_eq!(plan["result"]["inputs"], json!([plan["result"]["source"]]));
        fs::write(root.join(MODULE), [0xff, 0x80]).unwrap();
        apply_form_plan(root, &plan, "ru", true);
        assert_eq!(fs::read(root.join(MODULE)).unwrap(), [0xff, 0x80]);
    }
    let mut removal = event("OnOpen", None);
    for changed in [true, false] {
        let plan = preview(root, &removal);
        assert_eq!(plan["result"]["changed"], changed);
        assert_eq!(plan["result"]["inputs"], json!([plan["result"]["source"]]));
        let before = property_sample::files(root);
        let applied = apply_form_plan(root, &plan, "en", true);
        assert_eq!(applied["result"]["changed"], changed);
        if !changed {
            assert_eq!(property_sample::files(root), before);
        }
        assert_eq!(fs::read(root.join(MODULE)).unwrap(), [0xff, 0x80]);
        removal.as_object_mut().unwrap().remove("handler");
    }
    fs::write(
        root.join(XML),
        "<Form xmlns='http://v8.1c.ru/8.3/xcf/logform' version='2.20'><ChildItems><InputField name='Value' id='1'><Visible>true</Visible></InputField></ChildItems></Form>",
    )
    .unwrap();
    let plan = preview(
        root,
        &json!({"kind":"setProperty","target":{"kind":"element","id":1},
            "property":{"key":{"namespace":"http://v8.1c.ru/8.3/xcf/logform","name":"Visible"},
                "qualifiers":[],"value":{"Text":"false"}}}),
    );
    assert_eq!(plan["result"]["inputs"], json!([plan["result"]["source"]]));
    apply_form_plan(root, &plan, "en", true);
    assert!(
        fs::read_to_string(root.join(XML))
            .unwrap()
            .contains("<Visible>false</Visible>")
    );
    assert_eq!(fs::read(root.join(MODULE)).unwrap(), [0xff, 0x80]);
}

#[cfg(unix)]
#[test]
fn old_backend_schema_and_rejections_never_downgrade_or_retry_existing_handlers() {
    use std::{os::unix::fs::PermissionsExt, process::Command};

    use super::invoke;

    let dir = TestDir::new();
    let script = dir.0.join("component");
    fs::write(
        &script,
        "#!/bin/sh\nprintf '%s\\n' call >>calls\nprintf '%s\\n' \"$@\" >args\ncat >input\ncat stdout\nexit \"$STATUS\"\n",
    )
    .unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o700)).unwrap();
    let command = |tool: &str, write: bool| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_eska"));
        command
            .current_dir(&dir.0)
            .env("ESKA_PROJECT_BINARY", &script)
            .env("STATUS", "0")
            .args(["tools", "call", tool]);
        if write {
            command.arg("--allow-write");
        }
        command
    };
    let old = json!({"schema_version":1,"result":{
        "form":FORM,"snapshot":"a".repeat(64),"writable":true,
        "requestSchemas":{"form-edit":{"$defs":{"formOperation":{"oneOf":[{
            "type":"object","additionalProperties":false,"required":["kind","target","event"],
            "properties":{"kind":{"const":"setEvent"},"target":{"type":"object"},
                "event":{"type":"string"},"handler":{"type":["string","null"]}}
        }]}}}}
    }});
    fs::write(dir.0.join("stdout"), old.to_string()).unwrap();
    let read = invoke(
        &mut command("metadata.form_schema", false),
        Some(&json!({"formId":FORM})),
        true,
    );
    assert_eq!(read, old);
    let properties = &read["result"]["requestSchemas"]["form-edit"]["$defs"]["formOperation"]["oneOf"]
        [0]["properties"];
    assert!(properties.get("requireExisting").is_none());
    let request = json!({"schemaVersion":1,"request":{
        "form":FORM,"snapshot":"a".repeat(64),"operations":[checked_event("OnOpen")]
    }});
    let plan = json!({"schema_version":1,"result":{
        "schemaVersion":1,"valid":true,"changed":true,"operation":"form-edit","form":FORM,
        "source":{"encoding":"utf-8","value":"Documents/Sale/Forms/Card/Ext/Form.xml"},
        "inputs":[],"assignedIds":[],"changes":[],
        "prepared":{"request":request["request"],"sourceSnapshot":"b".repeat(64),
            "expectedOutputSnapshot":"c".repeat(64)}
    }});
    for (tool, field, payload, flag) in [
        ("metadata.form_preview", "request", request, "--input=-"),
        ("metadata.form_apply", "plan", plan, "--plan=-"),
    ] {
        let error = json!({"schema_version":1,"error":{"kind":"object_input_invalid",
        "details":{"field":field,"reason":if field == "request" {
            "invalid_request"
        } else {
            "invalid_prepared_request"
        }}}});
        fs::write(dir.0.join("stdout"), error.to_string()).unwrap();
        fs::write(dir.0.join("calls"), []).unwrap();
        let mut input = json!({});
        input[field] = payload.clone();
        let mut run = command(tool, field == "plan");
        run.env("STATUS", "1");
        assert_eq!(invoke(&mut run, Some(&input), false), error);
        assert_eq!(fs::read_to_string(dir.0.join("calls")).unwrap(), "call\n");
        assert_eq!(
            serde_json::from_slice::<Value>(&fs::read(dir.0.join("input")).unwrap()).unwrap(),
            payload
        );
        assert!(
            fs::read_to_string(dir.0.join("args"))
                .unwrap()
                .contains(flag)
        );
    }
}
