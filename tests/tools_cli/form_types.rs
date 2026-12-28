use std::{fmt::Write as _, fs, path::Path, process::Command};

use serde_json::{Value, json};

use super::{call, card_form_fixture, invoke, property_sample, support, workflow};

const FORM: &str = "document:Sale/form:Card";
const PAYLOAD: &str = "src/Documents/Sale/Forms/Card/Ext/Form.xml";
const TOOL: &str = "metadata.form_schema";

fn fixture() -> support::TestDir {
    let dir = card_form_fixture();
    for name in ["Товары", "Клиенты"] {
        let input = json!({"request":{"schemaVersion":1,"request":{
            "operation":"create","kind":"Catalog","name":name
        }}});
        let preview = call(
            &dir.0,
            &["call", "metadata.create_preview"],
            Some(&input),
            true,
        );
        call(
            &dir.0,
            &["call", "metadata.create_apply", "--allow-write"],
            Some(&json!({"plan":preview})),
            true,
        );
    }
    dir
}

fn direct(root: &Path, lang: &str, owner: Option<&str>, success: bool) -> Value {
    let mut command = Command::new(env!("CARGO_BIN_EXE_eska"));
    command.arg("--project-dir").arg(root).args([
        "--lang",
        lang,
        "metadata",
        "form-schema",
        "--form",
        FORM,
        "--format=json",
    ]);
    if let Some(owner) = owner {
        command.arg("--type-owner").arg(owner);
    }
    invoke(&mut command, None, success)
}

fn scoped(root: &Path, owner: &str, lang: &str) -> Value {
    call(
        root,
        &["call", TOOL, "--lang", lang],
        Some(&json!({"formId":FORM,"typeOwnerId":owner})),
        true,
    )
}

fn expected(full: &Value, owner: &str) -> Value {
    let (kind, name) = owner.split_once(':').unwrap();
    let mut options = full["typeOptions"].clone();
    options["choices"] = Value::Array(
        options["choices"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|choice| {
                choice["metadataKind"] == kind
                    && choice["key"]["name"]
                        .as_str()
                        .unwrap()
                        .split_once('.')
                        .is_some_and(|(_, suffix)| suffix == name)
            })
            .cloned()
            .collect(),
    );
    assert_eq!(options["choices"].as_array().unwrap().len(), 5);
    let mut result = json!({"typeOptions":options,"projection":{
        "version":1,"sections":["typeOptions"],"typeOwnerId":owner
    }});
    for key in [
        "schemaVersion",
        "form",
        "path",
        "snapshot",
        "xmlContext",
        "writable",
    ] {
        result[key] = full[key].clone();
    }
    json!({"schema_version":1,"result":result})
}

#[test]
fn selected_root_types_match_ordered_full_cli_choices_in_both_languages() {
    let dir = fixture();
    let before = property_sample::files(&dir.0);
    let full = direct(&dir.0, "en", None, true);
    assert_eq!(full, direct(&dir.0, "ru", None, true));
    let mut owners = Vec::new();
    for kind in ["catalog", "document"] {
        let list = call(
            &dir.0,
            &["call", "metadata.list"],
            Some(&json!({"kind":kind})),
            true,
        );
        for object in list["result"]["objects"].as_array().unwrap() {
            owners.push(object["id"]["objectId"].as_str().unwrap().to_owned());
        }
    }
    owners.sort();
    assert_eq!(
        owners,
        ["catalog:Клиенты", "catalog:Товары", "document:Sale"]
    );
    for owner in owners {
        let expected = expected(&full["result"], &owner);
        let (kind, name) = owner.split_once(':').unwrap();
        let tag = if kind == "catalog" {
            "Catalog"
        } else {
            "Document"
        };
        let choices = expected["result"]["typeOptions"]["choices"]
            .as_array()
            .unwrap();
        let families = ["Object", "Ref", "Selection", "List", "Manager"];
        for (choice, family) in choices.iter().zip(families) {
            assert_eq!(choice["key"]["name"], format!("{tag}{family}.{name}"));
            assert_eq!(
                choice["key"]["namespace"],
                "http://v8.1c.ru/8.1/data/enterprise/current-config"
            );
            assert_eq!(choice["member"], "Type");
            for language in ["ru-RU", "en-US"] {
                assert!(
                    choice["caption"][language]
                        .as_str()
                        .unwrap()
                        .ends_with(name)
                );
            }
        }
        assert_ne!(
            choices[1]["caption"]["ru-RU"],
            choices[1]["caption"]["en-US"]
        );
        for lang in ["ru", "en"] {
            assert_eq!(scoped(&dir.0, &owner, lang), expected);
            assert_eq!(direct(&dir.0, lang, Some(&owner), true), expected);
        }
    }
    assert_eq!(property_sample::files(&dir.0), before);
}

fn change(schema: &Value) -> Value {
    let choice = schema["typeOptions"]["choices"]
        .as_array()
        .unwrap()
        .iter()
        .find(|choice| choice["key"]["name"] == "CatalogRef.Товары")
        .unwrap();
    let ns = "http://v8.1c.ru/8.3/xcf/logform";
    json!({"request":{"schemaVersion":1,"request":{
        "form":schema["form"],"snapshot":schema["snapshot"],"operations":[{
            "kind":"addDefinition","section":"attribute","name":"ВыбранныйТовар",
            "properties":[{"key":{"namespace":ns,"name":"Type"},"qualifiers":[],
                "value":{"Record":[{
                    "key":{"namespace":"http://v8.1c.ru/8.1/data/core","name":choice["member"]},
                    "qualifiers":[],"value":{"QualifiedText":{
                        "key":choice["key"],"text":format!("cfg:{}", choice["key"]["name"].as_str().unwrap())
                    }}
                }]}}]
        },{
            "kind":"addElement","parent":{"kind":"root"},"element":{
                "kind":"InputField","name":"ПолеВыбранногоТовара","properties":[{
                    "key":{"namespace":ns,"name":"DataPath"},"qualifiers":[],
                    "value":{"Text":"ВыбранныйТовар"}
                }]
            }
        }]
    }}})
}

#[test]
fn returned_type_key_and_member_drive_real_preview_and_reviewed_apply() {
    let dir = fixture();
    let state = scoped(&dir.0, "catalog:Товары", "en");
    let request = change(&state["result"]);
    let before = property_sample::files(&dir.0);
    let preview = call(
        &dir.0,
        &["call", "metadata.form_preview"],
        Some(&request),
        true,
    );
    assert_eq!(preview["result"]["valid"], true);
    assert_eq!(property_sample::files(&dir.0), before);
    let tools = call(&dir.0, &["list"], None, true);
    let applied =
        workflow::apply_reviewed(&dir.0, &tools, "metadata.form_preview", &request, &preview);
    let after = direct(&dir.0, "en", None, true);
    let nodes = after["result"]["nodes"].as_array().unwrap();
    let attribute = nodes
        .iter()
        .find(|node| node["name"] == "ВыбранныйТовар")
        .unwrap();
    let field = nodes
        .iter()
        .find(|node| node["name"] == "ПолеВыбранногоТовара")
        .unwrap();
    let actual = &attribute["properties"][0]["property"]["value"]["Record"][0];
    let sent =
        &request["request"]["request"]["operations"][0]["properties"][0]["value"]["Record"][0];
    assert_eq!(actual["key"], sent["key"]);
    assert_eq!(
        actual["value"]["QualifiedText"]["key"],
        sent["value"]["QualifiedText"]["key"]
    );
    assert_eq!(
        field["properties"][0]["property"]["key"]["name"],
        "DataPath"
    );
    assert_eq!(
        field["properties"][0]["property"]["value"]["Text"],
        "ВыбранныйТовар"
    );
    assert_eq!(after["result"]["snapshot"], applied["result"]["snapshot"]);
    let current = property_sample::files(&dir.0);
    let rejected = call(
        &dir.0,
        &["call", "metadata.form_preview"],
        Some(&request),
        false,
    );
    assert_eq!(rejected["error"]["kind"], "property_conflict");
    assert_eq!(property_sample::files(&dir.0), current);
}

#[test]
fn selected_types_reject_unknown_nested_and_wrong_kind_ids_without_writing() {
    let dir = fixture();
    let before = property_sample::files(&dir.0);
    for lang in ["ru", "en"] {
        for (owner, kind) in [
            ("catalog:Missing", "unknown_object"),
            ("catalog:товары", "unknown_object"),
            ("document:Товары", "unknown_object"),
            ("document:Sale/attribute:Target", "invalid_field"),
            ("accumulation-register:Stock", "invalid_field"),
        ] {
            let reply = call(
                &dir.0,
                &["call", TOOL, "--lang", lang],
                Some(&json!({"formId":FORM,"typeOwnerId":owner})),
                false,
            );
            assert_eq!(reply["error"]["kind"], kind, "{owner}: {reply}");
            let cli = direct(&dir.0, lang, Some(owner), false);
            if kind == "invalid_field" {
                assert_eq!(cli["error"]["kind"], "form_invalid");
                assert_eq!(cli["error"]["details"]["field"], "typeOwnerId");
            } else {
                assert_eq!(cli, reply);
            }
        }
        let reply = call(
            &dir.0,
            &["call", TOOL, "--lang", lang],
            Some(&json!({"formId":"document:Sale/form:Missing","typeOwnerId":"catalog:Товары"})),
            false,
        );
        assert_eq!(reply["error"]["kind"], "unknown_object");
    }
    assert_eq!(property_sample::files(&dir.0), before);
}

#[test]
fn selected_type_declarations_are_isolated_between_workspace_members() {
    let dir = support::TestDir::new();
    for (member, source) in [("first", fixture()), ("second", card_form_fixture())] {
        let target = dir.0.join(member);
        fs::create_dir(&target).unwrap();
        fs::write(
            target.join("eska.toml"),
            format!("[project]\nname='{member}'\ntype='configuration'\n"),
        )
        .unwrap();
        fs::rename(source.0.join("src"), target.join("src")).unwrap();
    }
    fs::write(
        dir.0.join("eska.toml"),
        "[workspace]\n[workspace.members.first]\nconfiguration='first'\n[workspace.members.second]\nconfiguration='second'\n",
    ).unwrap();
    let before = property_sample::files(&dir.0);
    let query = |project: &str, success| {
        call(
            &dir.0,
            &["call", TOOL],
            Some(&json!({
                "project":project,"formId":FORM,"typeOwnerId":"catalog:Товары"
            })),
            success,
        )
    };
    assert_eq!(query("first", true)["result"]["form"], FORM);
    assert_eq!(query("second", false)["error"]["kind"], "unknown_object");
    assert_eq!(property_sample::files(&dir.0), before);
}

#[test]
fn selected_types_refresh_protection_snapshot_and_xml_context() {
    let dir = fixture();
    let path = dir.0.join(PAYLOAD);
    let initial = scoped(&dir.0, "catalog:Товары", "en");
    let permissions = fs::metadata(&path).unwrap().permissions();
    let mut readonly = permissions.clone();
    readonly.set_readonly(true);
    fs::set_permissions(&path, readonly).unwrap();
    let protected = scoped(&dir.0, "catalog:Товары", "en");
    let full = direct(&dir.0, "ru", None, true);
    let denied = call(
        &dir.0,
        &["call", "metadata.form_preview"],
        Some(&change(&protected["result"])),
        false,
    );
    fs::set_permissions(&path, permissions).unwrap();
    assert_eq!(denied["error"]["kind"], "property_read_only");
    assert_eq!(protected, expected(&full["result"], "catalog:Товары"));
    assert_eq!(protected["result"]["writable"], false);
    assert_eq!(
        protected["result"]["snapshot"],
        initial["result"]["snapshot"]
    );
    assert_eq!(
        protected["result"]["typeOptions"],
        initial["result"]["typeOptions"]
    );
    let owner_path = dir.0.join("src/Documents/Sale.xml");
    let owner = fs::read_to_string(&owner_path).unwrap();
    fs::write(&owner_path, owner.replace("2.20", "2.21")).unwrap();
    let mixed = scoped(&dir.0, "catalog:Товары", "ru");
    assert_eq!(mixed["result"]["snapshot"], initial["result"]["snapshot"]);
    assert_eq!(
        mixed["result"]["xmlContext"]["formOwnerXml"]["version"],
        "2.21"
    );
    assert_eq!(mixed["result"]["xmlContext"]["mixedXml"], true);
    fs::write(&owner_path, owner).unwrap();
    let request = change(&initial["result"]);
    let preview = call(
        &dir.0,
        &["call", "metadata.form_preview"],
        Some(&request),
        true,
    );
    let xml = fs::read_to_string(&path).unwrap();
    fs::write(&path, xml.replace("2.20", "2.21")).unwrap();
    let fresh = scoped(&dir.0, "catalog:Товары", "en");
    assert_ne!(fresh["result"]["snapshot"], initial["result"]["snapshot"]);
    assert_ne!(
        fresh["result"]["xmlContext"],
        initial["result"]["xmlContext"]
    );
    assert_eq!(
        fresh,
        expected(
            &direct(&dir.0, "en", None, true)["result"],
            "catalog:Товары"
        )
    );
    let before = property_sample::files(&dir.0);
    let rejected = call(
        &dir.0,
        &["call", "metadata.form_apply", "--allow-write"],
        Some(&json!({"plan":preview})),
        false,
    );
    assert_eq!(rejected["error"]["kind"], "property_conflict");
    assert_eq!(property_sample::files(&dir.0), before);
}

#[test]
fn large_declaration_catalog_keeps_selected_type_response_within_small_budget() {
    const BUDGET: usize = 16 * 1024;
    let dir = fixture();
    let original = scoped(&dir.0, "catalog:Товары", "en");
    let path = dir.0.join("src/Configuration.xml");
    let xml = fs::read_to_string(&path).unwrap();
    let mut declarations = String::new();
    for index in 0..1_000 {
        write!(
            declarations,
            "<Catalog>СинтетическийСправочник{index:04}</Catalog>"
        )
        .unwrap();
    }
    fs::write(
        &path,
        xml.replace("</ChildObjects>", &format!("{declarations}</ChildObjects>")),
    )
    .unwrap();
    let before = property_sample::files(&dir.0);
    let full = direct(&dir.0, "en", None, true);
    let selected = scoped(&dir.0, "catalog:Товары", "en");
    assert_eq!(selected, expected(&full["result"], "catalog:Товары"));
    assert_eq!(selected, original);
    let options = &full["result"]["typeOptions"];
    assert!(options["choices"].as_array().unwrap().len() > 5_000);
    assert!(serde_json::to_vec(options).unwrap().len() > BUDGET);
    assert!(serde_json::to_vec(&selected).unwrap().len() < BUDGET);
    assert_eq!(property_sample::files(&dir.0), before);
}
