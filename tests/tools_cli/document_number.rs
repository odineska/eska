//! Discovery, live validation and published document forms must agree on the same fields.

use super::{Value, call, json, property_sample};
use eska_project_core::project::metadata_edit::snapshot_bytes;
use std::{fs, path::Path};

const OWNER: &str = "src/Documents/Sale.xml";

fn disable_numbering(root: &Path) {
    let owner = root.join(OWNER);
    let xml = fs::read_to_string(&owner)
        .unwrap()
        .replace("<NumberLength>9", "<NumberLength>0")
        .replace("<CheckUnique>true", "<InputByString/><CheckUnique>false")
        .replace("<Autonumbering>true", "<Autonumbering>false");
    fs::write(owner, xml).unwrap();
}

fn request(preset: &str, fields: &Value) -> Value {
    json!({"request":{"schemaVersion":1,"request":{
        "operation":"create-document-form","owner":"document:Sale","name":"Main",
        "preset":preset,"fields":fields,"makeDefault":false
    }}})
}

fn schema(root: &Path, preset: &str) -> Value {
    let query = json!({"parent":"document:Sale","kind":"form"});
    let read = |lang| {
        call(
            root,
            &["call", "metadata.object_schema", "--lang", lang],
            Some(&query),
            true,
        )
    };
    let en = read("en");
    assert_eq!(en, read("ru"));
    let result = &en["result"];
    let presets = result["documentFormWizard"]["presets"].as_array().unwrap();
    let branches =
        result["requestSchemas"]["create-document-form"]["properties"]["request"]["oneOf"]
            .as_array()
            .unwrap();
    assert_eq!(presets.len(), 2);
    assert_eq!(branches.len(), 2);
    let state = presets.iter().find(|row| row["preset"] == preset).unwrap();
    assert_eq!(state["supported"], true);
    let fields = state["fields"].as_array().unwrap();
    assert!(fields.iter().all(|field| field["selected"] == true));
    let keys = json!(fields.iter().map(|field| &field["key"]).collect::<Vec<_>>());
    let branch = branches
        .iter()
        .find(|row| row["properties"]["preset"]["const"] == preset)
        .unwrap();
    let selection = &branch["properties"]["fields"];
    assert_eq!(selection["items"]["enum"], keys);
    assert_eq!(selection["maxItems"], fields.len());
    keys
}

fn assert_unknown_number(reply: &Value) {
    assert!(reply.get("result").is_none());
    assert_eq!(reply["error"]["kind"], "object_invalid");
    assert_eq!(
        reply["error"]["details"],
        json!({"field":"fields","reason":"unknown_field"})
    );
}

fn configure(root: &Path, version: &str, variant: &str) {
    let config = root.join("src/Configuration.xml");
    let xml = fs::read_to_string(&config)
        .unwrap()
        .replace("2.20", version)
        .replace(
            "</Properties>",
            &format!("<ScriptVariant>{variant}</ScriptVariant></Properties>"),
        );
    fs::write(config, xml).unwrap();
    let owner = root.join(OWNER);
    let xml = fs::read_to_string(&owner)
        .unwrap()
        .replace("2.20", version)
        .replace(
            "</ChildObjects>",
            r#"<Attribute uuid="66666666-6666-4666-8666-666666666666">
              <Properties><Name>Client</Name><Type><v8:Type>xs:string</v8:Type></Type></Properties>
            </Attribute>
            <TabularSection uuid="77777777-7777-4777-8777-777777777777">
              <Properties><Name>Lines</Name></Properties><ChildObjects>
                <Attribute uuid="88888888-8888-4888-8888-888888888888">
                  <Properties><Name>Number</Name><Type><v8:Type>xs:string</v8:Type></Type></Properties>
                </Attribute>
              </ChildObjects>
            </TabularSection></ChildObjects>"#,
        );
    fs::write(owner, xml).unwrap();
    disable_numbering(root);
}

#[test]
fn disabled_number_is_rejected_before_writing_and_absent_from_generated_paths() {
    for version in ["2.20", "2.22"] {
        check_disabled(
            version,
            "English",
            "card",
            &[
                "Object.Date",
                "Object.Client",
                "Object.Lines",
                "Object.Lines.LineNumber",
                "Object.Lines.Number",
            ],
        );
        check_disabled(
            version,
            "Russian",
            "card",
            &[
                "Объект.Дата",
                "Объект.Client",
                "Объект.Lines",
                "Объект.Lines.НомерСтроки",
                "Объект.Lines.Number",
            ],
        );
        check_disabled(
            version,
            "Russian",
            "list",
            &["Список", "Список.Дата", "Список.Client"],
        );
        check_disabled(
            version,
            "English",
            "list",
            &["List", "List.Date", "List.Client"],
        );
    }
}

fn check_disabled(version: &str, variant: &str, preset: &str, paths: &[&str]) {
    let dir = property_sample::fixture();
    let root = &dir.0;
    configure(root, version, variant);
    let before = property_sample::files(root);
    let keys = schema(root, preset);
    let expected = if preset == "card" {
        json!(["Date", "Client", "Lines.LineNumber", "Lines.Number"])
    } else {
        json!(["Date", "Client"])
    };
    assert_eq!(keys, expected);
    let reject = |lang| {
        call(
            root,
            &["call", "metadata.create_preview", "--lang", lang],
            Some(&request(preset, &json!(["Number"]))),
            false,
        )
    };
    let error = reject("en");
    assert_unknown_number(&error);
    assert_eq!(error, reject("ru"));
    let input = request(preset, &keys);
    let preview = call(
        root,
        &["call", "metadata.create_preview"],
        Some(&input),
        true,
    );
    assert_eq!(preview["result"]["prepared"]["request"]["fields"], keys);
    assert_eq!(property_sample::files(root), before);
    assert!(!root.join("src/Documents/Sale/Forms").exists());

    let relative = Path::new("Documents/Sale/Forms/Main/Ext/Form.xml");
    let file = preview["result"]["files"]
        .as_array()
        .unwrap()
        .iter()
        .find(|file| Path::new(file["path"]["value"].as_str().unwrap()) == relative)
        .unwrap();
    call(
        root,
        &["call", "metadata.create_apply", "--allow-write"],
        Some(&json!({"plan":preview})),
        true,
    );
    let bytes = fs::read(root.join("src").join(relative)).unwrap();
    assert_eq!(file["after"]["bytes"], bytes.len());
    assert_eq!(file["after"]["snapshot"], snapshot_bytes(&bytes));
    let form = roxmltree::Document::parse(std::str::from_utf8(&bytes).unwrap()).unwrap();
    assert_eq!(form.root_element().attribute("version"), Some("2.20"));
    assert_eq!(
        form.descendants()
            .filter(|node| node.has_tag_name("DataPath"))
            .map(|node| node.text().unwrap())
            .collect::<Vec<_>>(),
        paths
    );
}

#[test]
fn disabling_numbering_invalidates_a_reviewed_number_plan_without_writing() {
    let dir = property_sample::fixture();
    let root = &dir.0;
    assert_eq!(schema(root, "card"), json!(["Number", "Date"]));
    assert_eq!(schema(root, "list"), json!(["Date", "Number"]));
    let input = request("list", &json!(["Date", "Number"]));
    let preview = call(
        root,
        &["call", "metadata.create_preview"],
        Some(&input),
        true,
    );
    disable_numbering(root);
    // Apply opens the project write lock before rebuilding the plan.
    let service = root.join(".eska/metadata");
    fs::create_dir_all(&service).unwrap();
    fs::write(service.join("write.lock"), []).unwrap();
    let before = property_sample::files(root);
    let reply = call(
        root,
        &["call", "metadata.create_apply", "--allow-write"],
        Some(&json!({"plan":preview})),
        false,
    );
    assert_unknown_number(&reply);
    assert_eq!(property_sample::files(root), before);
    assert!(!root.join("src/Documents/Sale/Forms").exists());
}
