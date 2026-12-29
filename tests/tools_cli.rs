use serde_json::{Value, json};
use std::{
    io::Write as _,
    process::{Command, Stdio},
};

#[path = "fixtures/periodic-attribute/mod.rs"]
mod periodic_sample;

#[path = "tools_cli/accumulation_attribute.rs"]
mod accumulation_attribute;
#[path = "tools_cli/form_event.rs"]
mod form_event;
#[path = "tools_cli/form_properties.rs"]
mod form_properties;
#[path = "tools_cli/form_schema.rs"]
mod form_schema;
#[path = "tools_cli/form_types.rs"]
mod form_types;
#[path = "tools_cli/project_new.rs"]
mod project_new;
#[path = "tools_cli/qualified_attribute.rs"]
mod qualified_attribute;
#[path = "tools_cli/role_rights.rs"]
mod role_rights;
#[path = "tools_cli/workflow.rs"]
mod workflow;

fn call(root: &std::path::Path, args: &[&str], input: Option<&Value>, success: bool) -> Value {
    let mut command = Command::new(env!("CARGO_BIN_EXE_eska"));
    command
        .args(["--project-dir"])
        .arg(root)
        .arg("tools")
        .args(args);
    invoke(&mut command, input, success)
}

fn invoke(command: &mut Command, input: Option<&Value>, success: bool) -> Value {
    let bytes = input.map(|value| serde_json::to_vec(value).unwrap());
    invoke_bytes(command, bytes.as_deref(), success)
}

fn invoke_bytes(command: &mut Command, input: Option<&[u8]>, success: bool) -> Value {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    if let Some(input) = input {
        child.stdin.take().unwrap().write_all(input).unwrap();
    }
    let output = child.wait_with_output().unwrap();
    assert_eq!(
        output.status.code(),
        Some(i32::from(!success)),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    assert!(
        output.stderr.is_empty(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let value: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["schema_version"], 1);
    value
}

#[test]
fn discovery_and_schema_rejections_do_not_need_a_backend_or_project() {
    let root = std::path::Path::new("not-a-project");
    let list = call(root, &["list"], None, true);
    let list_ru = call(root, &["list", "--lang", "ru"], None, true);
    assert_eq!(list, list_ru);
    let tools = list["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 20);
    for (name, schema, effect) in [
        ("metadata.property_types", "types", "read"),
        ("metadata.property_choices", "choices", "read"),
        ("metadata.property_preview", "change", "preview"),
        ("metadata.property_apply", "change", "write"),
    ] {
        let tool = tools.iter().find(|tool| tool["name"] == name).unwrap();
        assert_eq!(tool["effect"], effect);
        assert_eq!(tool["requiresAllowWrite"], effect == "write");
        assert_eq!(tool["inputSchema"]["required"], json!(["request"]));
        assert_eq!(
            tool["inputSchemaFrom"],
            format!("metadata.inspect:result.editing.requestSchemas.{schema}")
        );
        assert_eq!(
            tool["discoveryFrom"],
            "metadata.inspect:result.editing.fields[].discovery"
        );
    }
    let missing_types = call(
        root,
        &["call", "metadata.property_types"],
        Some(&json!({})),
        false,
    );
    assert_eq!(missing_types["error"]["kind"], "missing_field");
    assert_eq!(missing_types["error"]["details"]["field"], "request");
    let invalid_types = call(
        root,
        &["call", "metadata.property_types"],
        Some(&json!({"request":[]})),
        false,
    );
    assert_eq!(invalid_types["error"]["kind"], "invalid_field");
    let creation = tools
        .iter()
        .find(|tool| tool["name"] == "metadata.create_schema")
        .unwrap();
    assert_eq!(creation["effect"], "read");
    assert_eq!(creation["requiresAllowWrite"], false);
    assert_eq!(creation["inputSchema"]["required"], json!(["owner"]));
    assert_eq!(
        creation["inputSchema"]["properties"]["kind"]["enum"],
        json!(["attribute", "resource", "dimension", "table-part"])
    );
    let invalid = call(
        root,
        &["call", "metadata.create_schema"],
        Some(&json!({"owner":"document:Sale","kind":"queue"})),
        false,
    );
    assert_eq!(invalid["error"]["kind"], "invalid_field");
    assert!(
        tools
            .iter()
            .any(|tool| tool["name"] == "metadata.create_apply"
                && tool["requiresAllowWrite"] == true)
    );
    let blocked = call(root, &["call", "metadata.create_apply"], None, false);
    assert_eq!(blocked["error"]["kind"], "write_flag_required");
    let unknown = call(root, &["call", "system.run"], None, false);
    assert_eq!(unknown["error"]["kind"], "unknown_tool");
    let missing = call(root, &["call", "metadata.inspect"], Some(&json!({})), false);
    assert_eq!(missing["error"]["details"]["field"], "objectId");
    let unknown_field = call(
        root,
        &["call", "metadata.list"],
        Some(&json!({"argv": ["--help"]})),
        false,
    );
    assert_eq!(unknown_field["error"]["kind"], "unknown_field");
    let invalid_limit = call(
        root,
        &["call", "metadata.list"],
        Some(&json!({"limit":501})),
        false,
    );
    assert_eq!(invalid_limit["error"]["kind"], "invalid_field");
}

#[path = "fixtures/choice-link-creation.rs"]
mod choice_creation;
#[path = "tools_cli/property_diagnostics.rs"]
mod property_diagnostics;
#[path = "fixtures/property-discovery/mod.rs"]
mod property_sample;
mod support;

fn write_owned_form_fixture(dir: &support::TestDir) -> (String, String) {
    let forms = dir.0.join("src/Documents/Sale/Forms");
    std::fs::create_dir_all(&forms).unwrap();
    let md = "http://v8.1c.ru/8.3/MDClasses";
    let form = format!(
        r#"<MetaDataObject xmlns="{md}" xmlns:s="http://v8.1c.ru/8.1/data/core">
      <Form uuid="44444444-4444-4444-8444-444444444444"><Properties><Name>Карточка</Name>
      <Synonym><s:item><s:lang>ru</s:lang><s:content>Продажа</s:content></s:item></Synonym>
      </Properties></Form></MetaDataObject>"#
    );
    std::fs::write(forms.join("Карточка.xml"), &form).unwrap();
    std::fs::write(forms.join("Wrong.xml"), &form).unwrap();
    let main = format!(
        r#"<m:DefaultObjectForm xmlns:m="{md}">Document.Sale.Form.Карточка</m:DefaultObjectForm>"#
    );
    let fields = format!(
        r#"{main}
        <AuxiliaryObjectForm>Document.Sale.Form.Карточка</AuxiliaryObjectForm>
        <DefaultListForm>Document.Sale.Form.Wrong</DefaultListForm>
        <DefaultChoiceForm>Document.Sale.Form.Absent</DefaultChoiceForm>
        <DefaultFolderForm>Document.Sale.Form.Карточка</DefaultFolderForm>
        <AuxiliaryChoiceForm>Document.Sale.Form.Карточка.Other</AuxiliaryChoiceForm>
        <AuxiliaryListForm/>
        <DefaultObjectForm xmlns="urn:alien">Document.Sale.Form.Карточка</DefaultObjectForm>"#
    );
    let path = dir.0.join("src/Documents/Sale.xml");
    let xml = std::fs::read_to_string(&path)
        .unwrap()
        .replacen("</Properties>", &format!("{fields}</Properties>"), 1)
        .replace(
            "<ChildObjects>",
            "<ChildObjects><Form>Карточка</Form><Form>Wrong</Form>",
        );
    let xml = format!("\u{feff}{xml}");
    std::fs::write(&path, &xml).unwrap();
    (xml, main)
}

#[test]
fn owned_form_references_match_cli_and_tools_and_preserve_the_editor_schema() {
    let dir = property_sample::fixture();
    let (xml, main) = write_owned_form_fixture(&dir);
    let before = property_sample::files(&dir.0);
    let id = "document:Sale";
    let mut previous = None;
    for locale in ["ru-RU", "en-US"] {
        let mut command = Command::new(env!("CARGO_BIN_EXE_eska"));
        command
            .current_dir(&dir.0)
            .args(["--lang", locale, "metadata", "inspect", "--object", id]);
        let cli = invoke(&mut command, None, true);
        let tool = call(
            &dir.0,
            &["call", "metadata.inspect", "--lang", locale],
            Some(&json!({"objectId":id})),
            true,
        );
        let result = &cli["result"];
        assert_eq!(&tool["result"], result);
        if let Some(previous) = previous {
            assert_eq!(&previous, result);
        }
        let fields = result["properties"].as_array().unwrap();
        let property = |key| {
            fields
                .iter()
                .find(|field| field["key"]["name"] == key)
                .unwrap()
        };
        let card = property("DefaultObjectForm");
        let range: std::ops::Range<usize> = serde_json::from_value(card["range"].clone()).unwrap();
        assert_eq!(&xml[range], main);
        assert_eq!(
            card["value"],
            json!({"kind":"text","text":"Document.Sale.Form.Карточка"})
        );
        assert_eq!(card["qualifiers"], json!([]));
        assert_eq!(
            card["presentation"],
            json!({
                "kind":"reference","metadataKind":"form","status":"resolved",
                "target":"document:Sale/form:Карточка",
                "category":{"ru-RU":"Форма","en-US":"Form"},
                "caption":{"ru-RU":"Продажа","en-US":"Продажа"},
                "detail":{"ru-RU":"Sale","en-US":"Sale"}
            })
        );
        assert_eq!(
            card["presentation"],
            property("AuxiliaryObjectForm")["presentation"]
        );
        for (key, status) in [
            ("DefaultListForm", "unavailable"),
            ("DefaultChoiceForm", "missing"),
        ] {
            let reference = &property(key)["presentation"];
            assert_eq!(reference["status"], status);
            assert!(reference.get("target").is_none());
        }
        for key in [
            "DefaultFolderForm",
            "AuxiliaryChoiceForm",
            "AuxiliaryListForm",
        ] {
            assert!(property(key).get("presentation").is_none());
        }
        assert!(fields.last().unwrap().get("presentation").is_none());
        let editor = result["editing"]["fields"]
            .as_array()
            .unwrap()
            .iter()
            .find(|field| field["path"][0]["key"]["name"] == "DefaultObjectForm")
            .unwrap();
        assert_eq!(editor["value"], card["value"]["text"]);
        assert_eq!(editor["schema"]["domain"], "DocumentForm");
        assert!(editor.get("presentation").is_none());
        assert_eq!(property_sample::files(&dir.0), before);
        previous = Some(result.clone());
    }
}

fn write_functional_option_fixture(dir: &support::TestDir, content: &str) -> String {
    let configuration = dir.0.join("src/Configuration.xml");
    let xml = std::fs::read_to_string(&configuration).unwrap().replace(
        "</ChildObjects>",
        "<FunctionalOption>SalesEnabled</FunctionalOption></ChildObjects>",
    );
    std::fs::write(configuration, xml).unwrap();
    let xml = format!(
        r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses" version="2.20"
        xmlns:xr="http://v8.1c.ru/8.3/xcf/readable">
        <FunctionalOption uuid="55555555-5555-4555-8555-555555555555">
        <Properties><Name>SalesEnabled</Name>{content}</Properties>
        </FunctionalOption></MetaDataObject>"#
    );
    let options = dir.0.join("src/FunctionalOptions");
    std::fs::create_dir_all(&options).unwrap();
    std::fs::write(options.join("SalesEnabled.xml"), &xml).unwrap();
    xml
}

#[test]
fn functional_option_content_matches_cli_and_tools_without_changing_raw_rows_or_source() {
    let dir = property_sample::fixture();
    let rows = [
        "Document.Sale.Attribute.Target",
        "Document.Sale",
        "Document.Sale.Attribute.Absent",
        "Document.Sale.Attribute.Target.Extra",
    ];
    let content = format!(
        "<Content><xr:Object>{}</xr:Object></Content>",
        rows.join("</xr:Object><xr:Object>")
    );
    let xml = write_functional_option_fixture(&dir, &content);
    let before = property_sample::files(&dir.0);
    let id = "functional-option:SalesEnabled";
    let mut previous = None;
    for locale in ["ru-RU", "en-US"] {
        let mut command = Command::new(env!("CARGO_BIN_EXE_eska"));
        command
            .current_dir(&dir.0)
            .args(["--lang", locale, "metadata", "inspect", "--object", id]);
        let cli = invoke(&mut command, None, true);
        let tool = call(
            &dir.0,
            &["call", "metadata.inspect", "--lang", locale],
            Some(&json!({"objectId":id})),
            true,
        );
        let result = &cli["result"];
        assert_eq!(&tool["result"], result);
        if let Some(previous) = previous {
            assert_eq!(&previous, result);
        }
        let property = result["properties"]
            .as_array()
            .unwrap()
            .iter()
            .find(|field| field["key"]["name"] == "Content")
            .unwrap();
        let range: std::ops::Range<usize> =
            serde_json::from_value(property["range"].clone()).unwrap();
        assert_eq!(&xml[range], content);
        assert_eq!(property["qualifiers"], json!([]));
        assert_eq!(property["value"]["kind"], "record");
        let fields = property["value"]["fields"].as_array().unwrap();
        assert_eq!(fields.len(), rows.len());
        for (field, raw) in fields.iter().zip(rows) {
            assert_eq!(
                field["key"],
                json!({
                    "namespace":"http://v8.1c.ru/8.3/xcf/readable", "name":"Object"
                })
            );
            assert_eq!(field["qualifiers"], json!([]));
            assert_eq!(field["value"], json!({"kind":"text","text":raw}));
        }
        for (field, target, caption) in [
            (&fields[0], "document:Sale/attribute:Target", "Target"),
            (&fields[1], "document:Sale", "Sale"),
        ] {
            let presentation = &field["presentation"];
            assert_eq!(presentation["kind"], "reference");
            assert_eq!(presentation["status"], "resolved");
            assert_eq!(presentation["target"], target);
            assert_eq!(
                presentation["caption"],
                json!({"ru-RU":caption,"en-US":caption})
            );
        }
        assert_eq!(
            fields[0]["presentation"]["detail"],
            json!({"ru-RU":"Sale","en-US":"Sale"})
        );
        assert!(fields[1]["presentation"].get("detail").is_none());
        assert_eq!(fields[2]["presentation"]["kind"], "reference");
        assert_eq!(fields[2]["presentation"]["status"], "missing");
        assert!(fields[2]["presentation"].get("target").is_none());
        assert!(fields[3].get("presentation").is_none());
        assert!(
            result["editing"]["fields"]
                .as_array()
                .unwrap()
                .iter()
                .all(|field| field["path"][0]["key"]["name"] != "Content")
        );
        assert_eq!(property_sample::files(&dir.0), before);
        previous = Some(result.clone());
    }
}

#[test]
fn empty_date_fill_caption_matches_cli_and_tools_without_changing_the_editor_value() {
    let dir = property_sample::fixture();
    let path = dir.0.join("src/Documents/Sale.xml");
    let fill = r#"<FillValue xsi:type="xs:dateTime">0001-01-01T00:00:00</FillValue>"#;
    let attribute = format!(
        r#"<Attribute uuid="77777777-7777-4777-8777-777777777777"><Properties>
        <Name>ДатаСобытия</Name>
        <Type><v8:Type>xs:dateTime</v8:Type><v8:DateQualifiers><v8:DateFractions>DateTime</v8:DateFractions></v8:DateQualifiers></Type>
        {fill}</Properties></Attribute>"#
    );
    let xml = std::fs::read_to_string(&path)
        .unwrap()
        .replace("</ChildObjects>", &format!("{attribute}</ChildObjects>"));
    std::fs::write(&path, &xml).unwrap();
    let before = property_sample::files(&dir.0);
    let id = "document:Sale/attribute:ДатаСобытия";
    let mut previous = None;
    for locale in ["ru-RU", "en-US"] {
        let mut command = Command::new(env!("CARGO_BIN_EXE_eska"));
        command
            .current_dir(&dir.0)
            .args(["--lang", locale, "metadata", "inspect", "--object", id]);
        let cli = invoke(&mut command, None, true);
        let tool = call(
            &dir.0,
            &["call", "metadata.inspect", "--lang", locale],
            Some(&json!({"objectId":id})),
            true,
        );
        let result = &cli["result"];
        assert_eq!(&tool["result"], result);
        if let Some(previous) = previous {
            assert_eq!(&previous, result);
        }
        let property = &result["properties"][2];
        assert_eq!(property["key"]["name"], "FillValue");
        assert_eq!(property["qualifiers"][0]["value"], "xs:dateTime");
        assert_eq!(
            property["value"],
            json!({"kind":"text","text":"0001-01-01T00:00:00",
            "caption":{"ru-RU":"Пустая дата","en-US":"Empty date"}})
        );
        let range: std::ops::Range<usize> =
            serde_json::from_value(property["range"].clone()).unwrap();
        assert_eq!(&xml[range], fill);
        let field = result["editing"]["fields"]
            .as_array()
            .unwrap()
            .iter()
            .find(|field| field["path"][0]["key"]["name"] == "FillValue")
            .unwrap();
        assert_eq!(field["value"], property["value"]["text"]);
        assert_eq!(
            field["schema"]["types"][0]["constraints"]["fractions"],
            "DateTime"
        );
        assert_eq!(property_sample::files(&dir.0), before);
        previous = Some(result.clone());
    }
}

#[test]
fn direct_type_constraints_match_cli_and_tools_without_changing_editing_or_source() {
    let dir = property_sample::fixture();
    let path = dir.0.join("src/Documents/Sale.xml");
    let content = "<v8:Type>xs:string</v8:Type><v8:Type>xs:dateTime</v8:Type><v8:Type>xs:decimal</v8:Type>
        <v8:NumberQualifiers><v8:Digits>12</v8:Digits><v8:FractionDigits>0</v8:FractionDigits><v8:AllowedSign>Any</v8:AllowedSign></v8:NumberQualifiers>
        <v8:StringQualifiers><v8:Length>0</v8:Length><v8:AllowedLength>Variable</v8:AllowedLength></v8:StringQualifiers>
        <v8:DateQualifiers><v8:DateFractions>DateTime</v8:DateFractions></v8:DateQualifiers>";
    let type_xml = format!("<Type>{content}</Type>");
    let other_xml = format!("<Other>{content}</Other>");
    let attribute = format!(
        r#"<Attribute uuid="77777777-7777-4777-8777-777777777778"><Properties>
        <Name>СмешанныйТип</Name>{type_xml}{other_xml}</Properties></Attribute>"#
    );
    let xml = std::fs::read_to_string(&path)
        .unwrap()
        .replace("</ChildObjects>", &format!("{attribute}</ChildObjects>"));
    std::fs::write(&path, &xml).unwrap();
    let before = property_sample::files(&dir.0);
    let id = "document:Sale/attribute:СмешанныйТип";
    let expected = [
        json!({"kind":"string","length":0,"allowedLength":"Variable"}),
        json!({"kind":"date","dateFractions":"DateTime"}),
        json!({"kind":"number","digits":12,"fractionDigits":0,"allowedSign":"Any"}),
    ];
    let mut previous = None;
    for locale in ["ru-RU", "en-US"] {
        let mut command = Command::new(env!("CARGO_BIN_EXE_eska"));
        command
            .current_dir(&dir.0)
            .args(["--lang", locale, "metadata", "inspect", "--object", id]);
        let cli = invoke(&mut command, None, true);
        let tool = call(
            &dir.0,
            &["call", "metadata.inspect", "--lang", locale],
            Some(&json!({"objectId":id})),
            true,
        );
        let result = &cli["result"];
        assert_eq!(&tool["result"], result);
        if let Some(previous) = previous {
            assert_eq!(&previous, result);
        }
        let properties = result["properties"].as_array().unwrap();
        let property = &properties[1];
        assert_eq!(property["key"]["name"], "Type");
        assert_eq!(property["presentation"]["kind"], "types");
        let items = property["presentation"]["items"].as_array().unwrap();
        assert_eq!(items.len(), expected.len());
        for ((item, constraints), (ru, en)) in items.iter().zip(&expected).zip([
            ("Строка", "String"),
            ("Дата", "Date"),
            ("Число", "Number"),
        ]) {
            assert_eq!(&item["constraints"], constraints);
            assert_eq!(item["caption"], json!({"ru-RU":ru,"en-US":en}));
        }
        for (item, ru, en) in [
            (&items[0], "Переменная", "Variable"),
            (&items[1], "Дата и время", "Date and time"),
            (&items[2], "Любой", "Any"),
        ] {
            assert!(item["detail"]["ru-RU"].as_str().unwrap().contains(ru));
            assert!(item["detail"]["en-US"].as_str().unwrap().contains(en));
        }
        let other = &properties[2];
        assert_eq!(other["key"]["name"], "Other");
        assert!(other.get("presentation").is_none());
        assert_eq!(other["value"], property["value"]);
        for (property, source) in [(property, &type_xml), (other, &other_xml)] {
            let range: std::ops::Range<usize> =
                serde_json::from_value(property["range"].clone()).unwrap();
            assert_eq!(&xml[range], source);
        }
        let fields = result["editing"]["fields"].as_array().unwrap();
        assert!(
            fields
                .iter()
                .all(|field| field["path"][0]["key"]["name"] != "Other")
        );
        assert!(
            fields
                .iter()
                .any(|field| field["path"][0]["key"]["name"] == "Type"
                    && field["schema"]["kind"] == "types")
        );
        let members: Vec<_> = fields
            .iter()
            .filter(|field| field["schema"]["kind"] == "dataType")
            .map(|field| field["value"].as_str().unwrap())
            .collect();
        assert_eq!(members, ["xs:string", "xs:dateTime", "xs:decimal"]);
        assert!(
            fields
                .iter()
                .all(|field| field["schema"].get("constraints").is_none()
                    && field.get("presentation").is_none())
        );
        assert_eq!(property_sample::files(&dir.0), before);
        previous = Some(result.clone());
    }
}

#[test]
fn property_type_and_value_choice_tools_route_exact_paths_and_type_keys_without_writing() {
    let dir = property_sample::fixture();
    let before = property_sample::files(&dir.0);
    let inspect = call(
        &dir.0,
        &["call", "metadata.inspect"],
        Some(&json!({"objectId":"document:Sale/attribute:Target"})),
        true,
    );
    let field = inspect["result"]["editing"]["fields"]
        .as_array()
        .unwrap()
        .iter()
        .find(|field| field["schema"]["domain"] == "choiceParameter")
        .unwrap();
    let discovery = &inspect["result"]["editing"]["discovery"];
    let extra = &field["discovery"]["additionalKeys"];
    assert_eq!(extra["excludeListedKeys"], true);
    let route = |key: &Value| &discovery["sources"][key.as_str().unwrap()];
    let types_tool = route(&extra["source"])["tool"].as_str().unwrap();
    let value_source = route(&extra["valueSource"]);
    assert_eq!(value_source["requiresKey"], true);
    let choices_tool = value_source["tool"].as_str().unwrap();
    let mut query = json!({"request":{
        "schemaVersion":discovery["schemaVersion"],"objectId":discovery["objectId"],"path":field["path"]
    }});
    let types = call(
        &dir.0,
        &["call", types_tool, "--lang", "en"],
        Some(&query),
        true,
    );
    assert_eq!(
        types,
        call(
            &dir.0,
            &["call", types_tool, "--lang", "ru"],
            Some(&query),
            true
        )
    );
    let reference = types["result"]["choices"]
        .as_array()
        .unwrap()
        .iter()
        .find(|choice| {
            !field["schema"]["types"]
                .as_array()
                .unwrap()
                .iter()
                .any(|known| known["key"] == choice["key"])
        })
        .unwrap();
    assert_eq!(reference["key"]["name"], "DocumentRef.Sale");
    query["request"]["key"] = reference["key"].clone();
    let choices = call(
        &dir.0,
        &["call", choices_tool, "--lang", "en"],
        Some(&query),
        true,
    );
    assert_eq!(
        choices,
        call(
            &dir.0,
            &["call", choices_tool, "--lang", "ru"],
            Some(&query),
            true
        )
    );
    assert_eq!(
        choices["result"]["choices"][0]["value"],
        "Document.Sale.EmptyRef"
    );
    let d = &field["discovery"];
    let mut change = json!({"kind":d["changeKind"],"key":reference["key"]});
    change[d["input"].as_str().unwrap()] =
        choices["result"]["choices"][0][value_source["resultMember"].as_str().unwrap()].clone();
    let request = json!({"request":{
        "schemaVersion":discovery["schemaVersion"],"objectId":discovery["objectId"],"path":field["path"],
        "snapshot":inspect["result"]["editing"]["snapshot"],"change":change
    }});
    let preview = discovery["preview"]["tool"].as_str().unwrap();
    let result = call(&dir.0, &["call", preview], Some(&request), true);
    assert_eq!(result["result"]["changed"], true);
    assert_eq!(
        call(
            &dir.0,
            &["call", "metadata.property_apply"],
            Some(&request),
            false
        )["error"]["kind"],
        "write_flag_required"
    );
    assert_eq!(property_sample::files(&dir.0), before);
}

#[test]
fn tools_create_root_and_catalog_then_inspect_using_discovered_id() {
    let dir = support::TestDir::new();
    let scaffold = json!({"name":"Демо"});
    assert_eq!(
        call(&dir.0, &["call", "project.new"], Some(&scaffold), false)["error"]["kind"],
        "write_flag_required"
    );
    let invalid = call(
        &dir.0,
        &["call", "project.new", "--allow-write"],
        Some(&json!({"name":"../outside"})),
        false,
    );
    assert_eq!(invalid["error"]["kind"], "invalid_field");
    call(
        &dir.0,
        &["call", "project.new", "--allow-write"],
        Some(&scaffold),
        true,
    );
    let root = dir.0.join("Демо");
    let source = root.join("src");
    assert!(root.join("eska.toml").is_file());
    let schema = call(
        &root,
        &["call", "metadata.object_schema"],
        Some(&json!({})),
        true,
    );
    assert!(schema["result"]["requestSchemas"]["create"].is_object());
    assert!(schema["result"].get("allowedProperties").is_none());
    let configuration_schema = call(
        &root,
        &["call", "metadata.object_schema"],
        Some(&json!({"kind":"configuration"})),
        true,
    );
    assert_eq!(
        configuration_schema["result"]["allowedProperties"],
        json!({})
    );
    assert_eq!(
        configuration_schema["result"]["propertyScope"]["coverage"],
        "complete"
    );
    assert_eq!(
        schema["result"]["xmlContext"]["rootXmlStatus"],
        "unavailable"
    );
    assert_eq!(
        schema["result"]["xmlContext"]["rootXmlVersion"],
        Value::Null
    );
    for (kind, name, path) in [
        ("Configuration", "Demo", source.join("Configuration.xml")),
        ("Catalog", "Клиенты", source.join("Catalogs/Клиенты.xml")),
    ] {
        let request = json!({"request":{"schemaVersion":1,"request":{"operation":"create","kind":kind,"name":name}}});
        let plan = call(
            &root,
            &["call", "metadata.create_preview"],
            Some(&request),
            true,
        );
        assert_eq!(plan["result"]["valid"], true);
        assert!(!path.exists());
        let apply = json!({"plan":plan});
        assert_eq!(
            call(
                &root,
                &["call", "metadata.create_apply"],
                Some(&apply),
                false
            )["error"]["kind"],
            "write_flag_required"
        );
        assert!(!path.exists());
        call(
            &root,
            &["call", "metadata.create_apply", "--allow-write"],
            Some(&apply),
            true,
        );
        let before = std::fs::read(&path).unwrap();
        assert!(
            call(
                &root,
                &["call", "metadata.create_apply", "--allow-write"],
                Some(&apply),
                false
            )["error"]["kind"]
                .is_string()
        );
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }
    discover_common_module_properties(&root);
    let tools = call(&root, &["list"], None, true);
    edit_catalog_comment(&root, &tools);
    let contract = &schema["result"]["requestSchemas"]["form-edit"];
    create_and_edit_document_form(&root, contract, &tools);
}

fn discover_common_module_properties(root: &std::path::Path) {
    let schema = call(
        root,
        &["call", "metadata.object_schema"],
        Some(&json!({"kind":"common-module"})),
        true,
    );
    let result = &schema["result"];
    assert_eq!(result["allowedKinds"], result["kinds"]);
    assert_eq!(
        result["allowedProperties"]["Server"],
        json!({"input":"propertyValues","kind":"boolean","values":["true","false","1","0"],"default":"true","required":false})
    );
    assert_eq!(
        result["propertyScope"],
        json!({"operation":"create","template":null,"coverage":"partial"})
    );
    assert_eq!(result["allowedProperties"]["ServerCall"]["kind"], "boolean");
    assert_eq!(
        result["allowedProperties"]["ServerCall"].get("default"),
        Some(&Value::Null)
    );
    let source = root.join("src");
    let configuration = source.join("Configuration.xml");
    let before = std::fs::read(&configuration).unwrap();
    let mut request = json!({"request":{"schemaVersion":1,"request":{
        "operation":"create","kind":"CommonModule","name":"DiscoveryProbe",
        "propertyValues":{
            "Server":result["allowedProperties"]["Server"]["default"],
            "ServerCall":result["allowedProperties"]["ServerCall"]["values"][0]
        }
    }}});
    let preview = call(
        root,
        &["call", "metadata.create_preview"],
        Some(&request),
        true,
    );
    assert_eq!(preview["result"]["valid"], true);
    for (key, reason) in [
        ("Invented", "unsupported_property"),
        ("Name", "structural_property"),
        ("uuid", "structural_property"),
    ] {
        request["request"]["request"]["propertyValues"] = json!({key:"true"});
        let rejected = call(
            root,
            &["call", "metadata.create_preview"],
            Some(&request),
            false,
        );
        assert_eq!(rejected["error"]["kind"], "object_invalid");
        assert_eq!(rejected["error"]["details"]["field"], "propertyValues");
        assert_eq!(rejected["error"]["details"]["reason"], reason);
    }
    assert_eq!(std::fs::read(configuration).unwrap(), before);
    assert!(!source.join("CommonModules").exists());
}

fn edit_catalog_comment(root: &std::path::Path, tools: &Value) {
    let list = call(
        root,
        &["call", "metadata.list"],
        Some(&json!({"kind":"catalog"})),
        true,
    );
    let id = list["result"]["objects"][0]["id"]["objectId"].clone();
    assert_eq!(id, "catalog:Клиенты");
    let creation = call(
        root,
        &["call", "metadata.create_schema"],
        Some(&json!({"owner":id,"kind":"attribute"})),
        true,
    );
    let parent = call(
        root,
        &["call", "metadata.object_schema"],
        Some(&json!({"parent":id})),
        true,
    );
    let context = &creation["result"]["xmlContext"];
    assert_eq!(context["rootXmlVersion"], "2.20");
    assert_eq!(context["targetXmlVersion"], "2.20");
    assert_eq!(context, &parent["result"]["xmlContext"]);
    let inspect = call(
        root,
        &["call", "metadata.inspect"],
        Some(&json!({"objectId":id})),
        true,
    );
    assert_eq!(inspect["result"]["object"]["name"], "Клиенты");
    let editor = &inspect["result"]["editing"];
    let comment = editor["fields"]
        .as_array()
        .unwrap()
        .iter()
        .find(|field| field["path"][0]["key"]["name"] == "Comment")
        .unwrap();
    let change = json!({"request":{
        "schemaVersion":1,"objectId":id,"snapshot":editor["snapshot"],
        "path":comment["path"],"change":{"kind":"text","value":"Для проверки Tools"}
    }});
    let catalog = root.join("src/Catalogs/Клиенты.xml");
    let bytes = std::fs::read(&catalog).unwrap();
    let name = editor["discovery"]["preview"]["tool"].as_str().unwrap();
    let preview = call(root, &["call", name], Some(&change), true);
    assert_eq!(preview["result"]["changed"], true);
    assert_eq!(std::fs::read(&catalog).unwrap(), bytes);
    let applied = workflow::apply_reviewed(root, tools, name, &change, &preview);
    assert_eq!(applied["result"]["applied"], true);
    assert_eq!(applied["result"]["objectId"], id);
    assert!(
        std::fs::read_to_string(&catalog)
            .unwrap()
            .contains("Для проверки Tools")
    );
}

fn create_and_edit_document_form(root: &std::path::Path, object_contract: &Value, tools: &Value) {
    for (kind, name, parent) in [
        ("Catalog", "Товары", None),
        ("Document", "Заявка", None),
        ("Form", "Карточка", Some("document:Заявка")),
    ] {
        let mut request = json!({"operation":"create","kind":kind,"name":name});
        if let Some(parent) = parent {
            request["parent"] = json!(parent);
        }
        let args = json!({"request":{"schemaVersion":1,"request":request}});
        let tool = "metadata.create_preview";
        let preview = call(root, &["call", tool], Some(&args), true);
        let applied = workflow::apply_reviewed(root, tools, tool, &args, &preview);
        assert_eq!(
            applied["result"]["snapshot"],
            preview["result"]["prepared"]["expectedOutputSnapshot"]
        );
    }
    let form = "document:Заявка/form:Карточка";
    let schema = call(
        root,
        &["call", "metadata.form_schema"],
        Some(&json!({"formId":form})),
        true,
    );
    let contract = &schema["result"]["requestSchemas"]["form-edit"];
    assert_eq!(schema["result"]["xmlContext"]["targetKind"], "formPayload");
    assert_eq!(schema["result"]["xmlContext"]["targetXmlVersion"], "2.20");
    assert_eq!(contract, object_contract);
    assert!(
        contract["$defs"]["formOperation"]["oneOf"]
            .as_array()
            .unwrap()
            .iter()
            .any(|op| op["properties"]["kind"]["const"] == "setUseAlways")
    );
    let change = form_schema::form_change(&schema["result"]);
    let path = root.join("src/Documents/Заявка/Forms/Карточка/Ext/Form.xml");
    let before = std::fs::read(&path).unwrap();
    let preview = call(
        root,
        &["call", "metadata.form_preview"],
        Some(&change),
        true,
    );
    assert_eq!(std::fs::read(&path).unwrap(), before);
    let applied = workflow::apply_reviewed(root, tools, "metadata.form_preview", &change, &preview);
    assert_eq!(
        applied["result"]["snapshot"],
        preview["result"]["prepared"]["expectedOutputSnapshot"]
    );
    assert!(std::fs::read_to_string(&path).unwrap().contains("Основное"));
    form_schema::check_applied(root, form, &path, &preview, &applied);
    check_opaque_form_property(root, &path, form);
}

#[test]
fn tools_visible_batch_preview_and_apply_keep_distant_xml() {
    let dir = card_form_fixture();
    let root = &dir.0;
    let path = root.join("src/Documents/Sale/Forms/Card/Ext/Form.xml");
    check_independent_visible_batches(root, &path, "document:Sale/form:Card");
}

fn card_form_fixture() -> support::TestDir {
    let dir = property_sample::fixture();
    let root = &dir.0;
    let create = json!({"request":{"schemaVersion":1,"request":{
        "operation":"create","kind":"Form","name":"Card","parent":"document:Sale"
    }}});
    let plan = call(
        root,
        &["call", "metadata.create_preview"],
        Some(&create),
        true,
    );
    call(
        root,
        &["call", "metadata.create_apply", "--allow-write"],
        Some(&json!({"plan":plan})),
        true,
    );
    dir
}

fn check_independent_visible_batches(root: &std::path::Path, path: &std::path::Path, form: &str) {
    for (marker, legacy) in [
        ("KEEP_Кириллица".to_owned(), true),
        (format!("KEEP_{}", "x".repeat(8 * 1024 * 1024)), false),
    ] {
        let xml = format!(
            "<Form xmlns='http://v8.1c.ru/8.3/xcf/logform' version='2.20'><ChildItems>\
             <InputField name='Первое' id='1'><Visible>true</Visible></InputField>\
             <!--{marker}-->\
             <InputField name='Второе' id='2'><Visible>false</Visible></InputField>\
             </ChildItems></Form>"
        );
        std::fs::write(path, &xml).unwrap();
        let schema = call(
            root,
            &["call", "metadata.form_schema", "--lang", "en"],
            Some(&json!({"formId":form,"sections":["nodes"]})),
            true,
        );
        let operation = |id: i64, value: &str| {
            json!({
                "kind":"setProperty","target":{"kind":"element","id":id},
                "property":{"key":{"namespace":"http://v8.1c.ru/8.3/xcf/logform","name":"Visible"},
                    "qualifiers":[],"value":{"Text":value}}
            })
        };
        let mut request = json!({"request":{"schemaVersion":1,"request":{
            "form":form,"snapshot":schema["result"]["snapshot"],
            "operations":[operation(1, "false"),operation(2, "true")]
        }}});
        let before = property_sample::files(root);
        let preview_in = |lang: &str| {
            call(
                root,
                &["call", "metadata.form_preview", "--lang", lang],
                Some(&request),
                true,
            )
        };
        let preview = preview_in("en");
        assert_eq!(preview, preview_in("ru"));
        assert_eq!(property_sample::files(root), before);
        assert_eq!(preview["result"]["valid"], true);
        assert_eq!(preview["result"]["changed"], true);
        assert_eq!(
            preview["result"]["inputs"],
            json!([preview["result"]["source"]])
        );
        let first = xml.find("<Visible>true</Visible>").unwrap() + "<Visible>".len();
        let second = xml.find("<Visible>false</Visible>").unwrap() + "<Visible>".len();
        assert_eq!(
            preview["result"]["changes"],
            json!([
                {"range":{"start":first,"end":first + 4},"replacement":"false"},
                {"range":{"start":second,"end":second + 5},"replacement":"true"}
            ])
        );
        assert!(!preview.to_string().contains("KEEP_"));
        let mut expected = xml.clone();
        expected.replace_range(second..second + 5, "true");
        expected.replace_range(first..first + 4, "false");

        std::fs::write(path, format!("{xml}\n")).unwrap();
        let stale = property_sample::files(root);
        let conflict = apply_form_plan(root, &preview, "en", false);
        assert_eq!(conflict["error"]["kind"], "property_conflict");
        assert_eq!(property_sample::files(root), stale);
        assert_eq!(apply_form_plan(root, &preview, "ru", false), conflict);
        assert_eq!(property_sample::files(root), stale);
        std::fs::write(path, &xml).unwrap();
        let applied = apply_form_plan(root, &preview, "en", true);
        assert!(!applied.to_string().contains("KEEP_"));
        assert_eq!(applied["result"]["changed"], true);
        assert_eq!(std::fs::read(path).unwrap(), expected.as_bytes());
        assert_eq!(
            applied["result"]["snapshot"],
            preview["result"]["prepared"]["expectedOutputSnapshot"]
        );
        let read = call(
            root,
            &["call", "metadata.form_schema"],
            Some(&json!({"formId":form,"sections":["nodes"]})),
            true,
        );
        assert_eq!(read["result"]["snapshot"], applied["result"]["snapshot"]);
        if legacy {
            check_visible_no_op(root, &mut request, &read["result"]["snapshot"]);
            check_legacy_visible_plan(root, path, &xml, &expected, &preview, first, second);
        }
    }
}

fn apply_form_plan(root: &std::path::Path, plan: &Value, lang: &str, success: bool) -> Value {
    call(
        root,
        &[
            "call",
            "metadata.form_apply",
            "--allow-write",
            "--lang",
            lang,
        ],
        Some(&json!({"plan":plan})),
        success,
    )
}

fn check_visible_no_op(root: &std::path::Path, request: &mut Value, snapshot: &Value) {
    let before = property_sample::files(root);
    request["request"]["request"]["snapshot"].clone_from(snapshot);
    let plan = call(
        root,
        &["call", "metadata.form_preview"],
        Some(request),
        true,
    );
    assert_eq!(plan["result"]["changed"], false);
    assert_eq!(plan["result"]["changes"], json!([]));
    let result = apply_form_plan(root, &plan, "ru", true);
    assert_eq!(result["result"]["changed"], false);
    assert_eq!(&result["result"]["snapshot"], snapshot);
    assert_eq!(property_sample::files(root), before);
}

fn check_legacy_visible_plan(
    root: &std::path::Path,
    path: &std::path::Path,
    xml: &str,
    expected: &str,
    preview: &Value,
    first: usize,
    second: usize,
) {
    std::fs::write(path, xml).unwrap();
    let before = property_sample::files(root);
    for field in ["sourceSnapshot", "expectedOutputSnapshot"] {
        let mut forged = preview.clone();
        forged["result"]["prepared"][field] = json!("0".repeat(64));
        let rejected = apply_form_plan(root, &forged, "en", false);
        assert_eq!(rejected["error"]["kind"], "property_conflict");
        assert_eq!(property_sample::files(root), before);
    }
    let mut legacy = preview.clone();
    // The old difference also trimmed the common trailing "e" in false/true.
    legacy["result"]["changes"] = json!([{
        "range":{"start":first,"end":second + 4},
        "replacement":&expected[first..second + 4]
    }]);
    let applied = apply_form_plan(root, &legacy, "ru", true);
    assert_eq!(std::fs::read(path).unwrap(), expected.as_bytes());
    assert_eq!(
        applied["result"]["snapshot"],
        preview["result"]["prepared"]["expectedOutputSnapshot"]
    );
}

fn check_opaque_form_property(root: &std::path::Path, path: &std::path::Path, form: &str) {
    let xml = include_str!("../crates/eska-project/tests/fixtures/form-properties.xml");
    std::fs::write(path, xml).unwrap();
    let schema = call(
        root,
        &["call", "metadata.form_schema"],
        Some(&json!({"formId":form})),
        true,
    );
    let schema = &schema["result"];
    form_schema::check_read(root, form, schema);
    let table = &schema["nodes"][1];
    form_properties::check_table(root, form, schema, table);
    let row = &table["properties"][0];
    assert_eq!(row["property"]["key"]["name"], "RowFilter");
    assert_eq!(row["writable"], false);
    assert_eq!(row["reason"], "unverified_property");
    let removal = json!({"request":{"schemaVersion":1,"request":{
        "form":form,"snapshot":schema["snapshot"],"operations":[{
            "kind":"removeProperty","target":table["target"],"key":row["property"]["key"]
        }]
    }}});
    let reply = call(
        root,
        &["call", "metadata.form_preview"],
        Some(&removal),
        false,
    );
    assert_eq!(reply["error"]["kind"], "form_invalid");
    assert_eq!(reply["error"]["details"]["reason"], row["reason"]);
    assert_eq!(std::fs::read_to_string(path).unwrap(), xml);
}

#[test]
fn tools_periodic_attribute_boolean_number_and_reference_discovery_matches_verified_profiles() {
    let dir = support::TestDir::new();
    std::fs::write(dir.0.join("eska.toml"), "[project]\ntype='configuration'\n").unwrap();
    let source = dir.0.join("src");
    std::fs::create_dir_all(source.join("InformationRegisters")).unwrap();
    let configuration = "<MetaDataObject xmlns='http://v8.1c.ru/8.3/MDClasses' version='2.20'><Configuration uuid='11111111-1111-4111-8111-111111111111'><Properties><Name>Demo</Name></Properties><ChildObjects><InformationRegister>Codes</InformationRegister><ChartOfCharacteristicTypes>Properties</ChartOfCharacteristicTypes><Enum>States</Enum></ChildObjects></Configuration></MetaDataObject>";
    std::fs::write(source.join("Configuration.xml"), configuration).unwrap();
    std::fs::create_dir(source.join("ChartsOfCharacteristicTypes")).unwrap();
    let chart = source.join("ChartsOfCharacteristicTypes/Properties.xml");
    let chart_xml = "<MetaDataObject xmlns='http://v8.1c.ru/8.3/MDClasses' version='2.20'><ChartOfCharacteristicTypes uuid='33333333-3333-4333-8333-333333333333'><Properties><Name>Properties</Name></Properties><ChildObjects/></ChartOfCharacteristicTypes></MetaDataObject>";
    std::fs::write(&chart, chart_xml).unwrap();
    std::fs::create_dir_all(source.join("Enums")).unwrap();
    let enumeration = source.join("Enums/States.xml");
    let enum_xml = "<MetaDataObject xmlns='http://v8.1c.ru/8.3/MDClasses' version='2.20'><Enum uuid='44444444-4444-4444-8444-444444444444'><Properties><Name>States</Name></Properties><ChildObjects/></Enum></MetaDataObject>";
    std::fs::write(&enumeration, enum_xml).unwrap();
    let owner = source.join("InformationRegisters/Codes.xml");
    for &(mode, period, main, supported, expected) in periodic_sample::SCALARS {
        let xml = periodic_attribute_xml(mode, period, main, false);
        std::fs::write(&owner, &xml).unwrap();
        let input = json!({"owner":"information-register:Codes","kind":"attribute"});
        let schema = call(
            &dir.0,
            &["call", "metadata.create_schema", "--lang", "en"],
            Some(&input),
            true,
        );
        assert_eq!(
            schema,
            call(
                &dir.0,
                &["call", "metadata.create_schema", "--lang", "ru"],
                Some(&input),
                true
            )
        );
        let all = call(
            &dir.0,
            &["call", "metadata.create_schema", "--lang", "en"],
            Some(&json!({"owner":"information-register:Codes","allKinds":true})),
            true,
        );
        periodic_sample::assert_all_kinds(&schema["result"], &all["result"]);
        if mode == "RecorderSubordinate" && period == "RecorderPosition" && !main {
            assert_information_add_unavailable(&dir.0, &schema["result"]);
        }
        let choices = schema["result"]["capabilities"]["primitiveTypes"]
            .as_array()
            .unwrap();
        let boolean = choices
            .iter()
            .find(|choice| choice["default"]["kind"] == "boolean");
        assert_eq!(boolean.is_some(), supported, "{mode} {period} main={main}");
        if let Some(boolean) = boolean {
            assert_eq!(schema["result"]["writable"], true);
            assert_eq!(boolean["default"], json!({"kind":"boolean"}));
            for locale in ["ru-RU", "en-US"] {
                assert_ne!(boolean["caption"][locale].as_str().unwrap(), "");
            }
        }
        let caps = &schema["result"]["capabilities"];
        let number = choices
            .iter()
            .find(|choice| choice["default"]["kind"] == "number");
        assert_eq!(number.is_some(), !expected.is_empty());
        if let Some(choice) = number {
            let qualifiers: Vec<_> = expected.iter().map(|&(digits, scale, sign)| {
                json!({"digits":digits,"fractionDigits":scale,"nonNegative":sign})
            }).collect();
            assert_eq!(caps["numberQualifiers"], json!(qualifiers));
            let mut default = qualifiers[0].clone();
            default["kind"] = json!("number");
            assert_eq!(choice["default"], default);
            assert_eq!(choice["caption"], json!({"ru-RU":"Число","en-US":"Number"}));
            assert_eq!(schema["result"]["xmlContext"]["mixedXml"], false);
        } else {
            assert!(caps.get("numberQualifiers").is_none());
        }
        assert_periodic_reference(&schema["result"]["references"], mode, period, main);
        assert_eq!(std::fs::read_to_string(&enumeration).unwrap(), enum_xml);
        assert_eq!(std::fs::read_to_string(&chart).unwrap(), chart_xml);
        assert_eq!(std::fs::read_to_string(&owner).unwrap(), xml);
        assert_eq!(
            std::fs::read_to_string(source.join("Configuration.xml")).unwrap(),
            configuration
        );
    }
    assert_periodic_day_attribute_profiles(&dir.0, &owner);
}

// Information-register discovery never authorizes the Tools add workflow.
fn assert_information_add_unavailable(root: &std::path::Path, schema: &Value) {
    let (digits, fraction, sign) = periodic_sample::INVALID_NUMBER_TUPLE;
    for value in [
        json!({"kind":"boolean"}),
        json!({"kind":"number","digits":digits,"fractionDigits":fraction,"nonNegative":sign}),
    ] {
        let input = json!({"request":{"schemaVersion":1,"request":{
            "owner":schema["owner"],"snapshot":schema["snapshot"],
            "kind":"attribute","name":"Confirmed","types":[value]
        }}});
        let error = call(root, &["call", "metadata.add_preview"], Some(&input), false);
        assert_eq!(error["error"]["kind"], "creation_input_invalid");
        assert_eq!(
            error["error"]["details"],
            json!({"field":"request","reason":"invalid_request"})
        );
    }
}

fn periodic_attribute_xml(mode: &str, period: &str, main: bool, last: bool) -> String {
    format!(
        "<MetaDataObject xmlns='http://v8.1c.ru/8.3/MDClasses' version='2.20'><InformationRegister uuid='22222222-2222-4222-8222-222222222222'><Properties><Name>Codes</Name><InformationRegisterPeriodicity>{period}</InformationRegisterPeriodicity><WriteMode>{mode}</WriteMode><MainFilterOnPeriod>{main}</MainFilterOnPeriod><EnableTotalsSliceFirst>false</EnableTotalsSliceFirst><EnableTotalsSliceLast>{last}</EnableTotalsSliceLast></Properties><ChildObjects/></InformationRegister></MetaDataObject>"
    )
}

fn assert_periodic_day_attribute_profiles(root: &std::path::Path, owner: &std::path::Path) {
    let input = json!({"owner":"information-register:Codes","kind":"attribute"});
    for last in [false, true] {
        let xml = periodic_attribute_xml("Independent", "Day", true, last);
        std::fs::write(owner, &xml).unwrap();
        let schema = call(
            root,
            &["call", "metadata.create_schema", "--lang", "en"],
            Some(&input),
            true,
        );
        assert_eq!(
            schema,
            call(
                root,
                &["call", "metadata.create_schema", "--lang", "ru"],
                Some(&input),
                true
            )
        );
        assert_eq!(schema["result"]["writable"], true);
        let caps = &schema["result"]["capabilities"];
        let types = caps["primitiveTypes"].as_array().unwrap();
        if last {
            assert_eq!(types.len(), 1);
            assert_eq!(
                types[0]["default"],
                json!({"kind":"string","length":120,"fixed":false})
            );
            assert_eq!(caps["limits"]["stringLengthMin"], 120);
            assert_eq!(caps["limits"]["stringLengthMax"], 120);
            assert_eq!(caps["stringFixedSupported"], false);
            assert_eq!(caps["allowedLength"].as_array().unwrap().len(), 1);
            assert_eq!(caps["allowedLength"][0]["value"], false);
            assert_eq!(schema["result"]["references"], json!([]));
        } else {
            let fractions: Vec<_> = caps["dateFractions"]
                .as_array()
                .unwrap()
                .iter()
                .map(|choice| choice["value"].as_str().unwrap())
                .collect();
            assert_eq!(fractions, ["date", "dateTime"]);
            let date = types
                .iter()
                .find(|choice| choice["default"]["kind"] == "date")
                .unwrap();
            assert_eq!(
                date["default"],
                json!({"kind":"date","fractions":"dateTime"})
            );
        }
        assert_eq!(std::fs::read_to_string(owner).unwrap(), xml);
    }
}

fn assert_periodic_reference(references: &Value, mode: &str, period: &str, main: bool) {
    let references = references.as_array().unwrap();
    let (object, name) = match (mode, period, main) {
        ("RecorderSubordinate", "RecorderPosition", false) => (
            "chart-of-characteristic-types:Properties",
            "ChartOfCharacteristicTypesRef.Properties",
        ),
        ("Independent", "Second", false)
        | ("Independent", "Day", _)
        | ("Independent", "Month", true) => ("enum:States", "EnumRef.States"),
        _ => {
            assert!(references.is_empty(), "{mode} {period} main={main}");
            return;
        }
    };
    assert_eq!(references.len(), 1);
    assert_eq!(references[0]["object"], object);
    assert_eq!(
        references[0]["key"],
        json!({"namespace":"http://v8.1c.ru/8.1/data/enterprise/current-config","name":name})
    );
}

#[test]
fn register_discovery_public_schema_rejects_conflicts_before_backend_resolution() {
    let root = std::path::Path::new("not-a-project");
    let list = call(root, &["list"], None, true);
    let tools = list["result"]["tools"].as_array().unwrap();
    let mut matching = tools
        .iter()
        .filter(|tool| tool["name"] == "metadata.create_schema");
    let tool = matching.next().unwrap();
    assert!(matching.next().is_none());
    assert_eq!(tool["effect"], "read");
    assert_eq!(tool["requiresAllowWrite"], false);
    let schema = &tool["inputSchema"];
    assert_eq!(schema["additionalProperties"], false);
    assert_eq!(
        schema["properties"]["allKinds"],
        json!({"type":"boolean","default":false})
    );
    assert_eq!(
        schema["if"],
        json!({"required":["allKinds"],"properties":{"allKinds":{"const":true}}})
    );
    assert_eq!(schema["then"]["not"], json!({"required":["kind"]}));
    assert_eq!(
        schema["then"]["properties"]["owner"]["pattern"],
        "^(information-register|accumulation-register):[^/]+$"
    );
    for (request, field) in [
        (json!({"allKinds":true}), "owner"),
        (json!({"owner":"document:Sale","allKinds":true}), "owner"),
        (
            json!({"owner":"information-register:Codes/resource:X","allKinds":true}),
            "owner",
        ),
        (
            json!({"owner":"information-register:Codes","kind":"resource","allKinds":true}),
            "kind",
        ),
        (
            json!({"owner":"information-register:Codes","allKinds":"true"}),
            "allKinds",
        ),
        (
            json!({"owner":"information-register:Codes","allKinds":null}),
            "allKinds",
        ),
    ] {
        let rejected = call(
            root,
            &["call", "metadata.create_schema"],
            Some(&request),
            false,
        );
        assert_eq!(rejected["error"]["details"]["field"], field);
    }
}

fn assert_monthly_register_discovery(dir: &std::path::Path, explicit: &Value) {
    let query = |lang: &str, input: Value| {
        call(
            dir,
            &["call", "metadata.create_schema", "--lang", lang],
            Some(&input),
            true,
        )
    };
    let owner = "information-register:Codes";
    assert_eq!(
        &query(
            "ru",
            json!({"owner":owner,"kind":"attribute","allKinds":false})
        ),
        explicit
    );
    let all = query("ru", json!({"owner":owner,"allKinds":true}));
    assert_eq!(all, query("en", json!({"owner":owner,"allKinds":true})));
    let result = &all["result"];
    assert_eq!(result["snapshot"], explicit["result"]["snapshot"]);
    assert_eq!(result["xmlContext"], explicit["result"]["xmlContext"]);
    assert_eq!(result["kindRequired"], true);
    assert_eq!(result["availableKinds"], json!(["resource", "attribute"]));
    let options = result["kindOptions"].as_array().unwrap();
    for option in options {
        let index = usize::try_from(option["typeSet"].as_u64().unwrap()).unwrap();
        let set = &result["typeSets"][index];
        if option["value"] == "attribute" {
            assert_eq!(set["capabilities"]["primitiveTypes"], json!([]));
            assert_eq!(set["referenceIds"], json!(["document:Sale"]));
        } else {
            assert_eq!(set["referenceIds"], json!([]));
        }
    }
    assert_eq!(
        result["referencesById"]["document:Sale"],
        explicit["result"]["references"][0]
    );
}

#[test]
fn tools_monthly_attribute_offers_only_the_document_with_all_three_flags_off() {
    let dir = support::TestDir::new();
    std::fs::write(dir.0.join("eska.toml"), "[project]\ntype='configuration'\n").unwrap();
    let source = dir.0.join("src");
    for folder in ["Documents", "InformationRegisters"] {
        std::fs::create_dir_all(source.join(folder)).unwrap();
    }
    let configuration = "<MetaDataObject xmlns='http://v8.1c.ru/8.3/MDClasses' version='2.20'><Configuration uuid='11111111-1111-4111-8111-111111111111'><Properties><Name>Demo</Name></Properties><ChildObjects><InformationRegister>Codes</InformationRegister><Document>Sale</Document></ChildObjects></Configuration></MetaDataObject>";
    std::fs::write(source.join("Configuration.xml"), configuration).unwrap();
    let document = "<MetaDataObject xmlns='http://v8.1c.ru/8.3/MDClasses' version='2.20'><Document uuid='22222222-2222-4222-8222-222222222222'><Properties><Name>Sale</Name></Properties><ChildObjects/></Document></MetaDataObject>";
    let target = source.join("Documents/Sale.xml");
    std::fs::write(&target, document).unwrap();
    let owner = source.join("InformationRegisters/Codes.xml");
    let input = json!({"owner":"information-register:Codes","kind":"attribute"});
    for (main, first, last) in [
        (false, false, false),
        (true, false, false),
        (false, true, false),
        (false, false, true),
    ] {
        let xml = format!(
            "<MetaDataObject xmlns='http://v8.1c.ru/8.3/MDClasses' version='2.20'><InformationRegister uuid='33333333-3333-4333-8333-333333333333'><Properties><Name>Codes</Name><InformationRegisterPeriodicity>Month</InformationRegisterPeriodicity><WriteMode>Independent</WriteMode><MainFilterOnPeriod>{main}</MainFilterOnPeriod><EnableTotalsSliceFirst>{first}</EnableTotalsSliceFirst><EnableTotalsSliceLast>{last}</EnableTotalsSliceLast></Properties><ChildObjects/></InformationRegister></MetaDataObject>"
        );
        std::fs::write(&owner, &xml).unwrap();
        let schema = |lang: &str| {
            call(
                &dir.0,
                &["call", "metadata.create_schema", "--lang", lang],
                Some(&input),
                true,
            )
        };
        let en = schema("en");
        assert_eq!(en, schema("ru"));
        let result = &en["result"];
        if main || first || last {
            assert_eq!(result["references"], json!([]));
        } else {
            assert_eq!(result["writable"], true);
            assert_eq!(result["capabilities"]["primitiveTypes"], json!([]));
            let choices = result["references"].as_array().unwrap();
            assert_eq!(choices.len(), 1);
            assert_eq!(choices[0]["object"], "document:Sale");
            assert_eq!(choices[0]["key"]["name"], "DocumentRef.Sale");
            assert_monthly_register_discovery(&dir.0, &en);
        }
        assert_eq!(std::fs::read_to_string(&owner).unwrap(), xml);
        assert_eq!(std::fs::read_to_string(&target).unwrap(), document);
    }
}

#[path = "tools_cli/document_number.rs"]
mod document_number;

#[test]
fn document_form_wizard_routes_contextual_schemas_to_the_existing_reviewed_plan() {
    let dir = property_sample::fixture();
    let root = &dir.0;
    let before = property_sample::files(root);
    let list = call(root, &["list"], None, true);
    let tools = list["result"]["tools"].as_array().unwrap();
    let tool = |name: &str| tools.iter().find(|tool| tool["name"] == name).unwrap();
    assert_eq!(tool("metadata.object_schema")["effect"], "read");
    let preview = tool("metadata.create_preview");
    assert_eq!(preview["effect"], "preview");
    assert_eq!(
        preview["discoveryFrom"],
        "metadata.object_schema:result.documentFormWizard"
    );
    let routes = &preview["inputSchemaFromByOperation"];
    let input = &preview["workflow"]["previewInput"];
    let sources = &input["schemaFromByOperation"];
    assert_eq!(sources["create"], input["schemaFrom"]);
    assert_eq!(
        sources["create-document-form"],
        json!({"tool":"metadata.object_schema","pointer":"/result/requestSchemas/create-document-form"})
    );
    assert_eq!(
        preview["workflow"],
        tool("metadata.create_apply")["workflow"]
    );
    assert_eq!(routes["create"], preview["inputSchemaFrom"]);
    assert_eq!(
        routes["create-document-form"],
        "metadata.object_schema:result.requestSchemas.create-document-form"
    );
    let schema = call(
        root,
        &["call", "metadata.object_schema"],
        Some(&json!({"parent":"document:Sale","kind":"form"})),
        true,
    );
    let result = &schema["result"];
    let wizard = &result["documentFormWizard"];
    let contract = &result["requestSchemas"]["create-document-form"]["properties"];
    let presets = wizard["presets"].as_array().unwrap();
    assert_eq!(presets.len(), 2);
    let mut plans = Vec::new();
    for preset in presets {
        assert_eq!(preset["supported"], true);
        let fields: Vec<_> = preset["fields"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|field| field["selected"] == true)
            .map(|field| &field["key"])
            .collect();
        assert!(fields.iter().all(|key| **key != "Target")); // Composite attribute.
        let input = json!({"request":{
            "schemaVersion":contract["schemaVersion"]["const"],
            "request":{"operation":contract["request"]["properties"]["operation"]["const"],
                "owner":wizard["owner"],"name":preset["defaultName"],"preset":preset["preset"],
                "fields":fields,"makeDefault":true,"expectedDefault":preset["defaultForm"]}
        }});
        let plan = call(
            root,
            &["call", "metadata.create_preview"],
            Some(&input),
            true,
        );
        assert_eq!(
            plan["result"]["prepared"]["request"],
            input["request"]["request"]
        );
        let apply = json!({"plan":plan});
        let denied = call(
            root,
            &["call", "metadata.create_apply"],
            Some(&apply),
            false,
        );
        assert_eq!(denied["error"]["kind"], "write_flag_required");
        plans.push(apply);
    }
    assert_eq!(property_sample::files(root), before);
    let apply = ["call", "metadata.create_apply", "--allow-write"];
    let result = call(root, &apply, Some(&plans[0]), true);
    assert_eq!(
        result["result"]["snapshot"],
        plans[0]["plan"]["result"]["prepared"]["expectedOutputSnapshot"]
    );
    let after = property_sample::files(root);
    assert_ne!(after, before);
    // Creating the first preset changes the shared owner, invalidating the other plan.
    let stale = call(root, &apply, Some(&plans[1]), false);
    assert_eq!(stale["error"]["kind"], "property_conflict");
    assert_eq!(property_sample::files(root), after);
}

#[path = "fixtures/accumulation-resource/mod.rs"]
mod accumulation_sample;

#[test]
fn tools_accumulation_resource_discovery_does_not_authorize_generic_object_creation() {
    for (register_type, owner_lock) in accumulation_sample::PROFILES {
        check_accumulation_resource(register_type, owner_lock);
    }
}

fn check_accumulation_resource(register_type: &str, owner_lock: &str) {
    let dir = support::TestDir::new();
    let root = &dir.0;
    accumulation_sample::populate(root, register_type, owner_lock);
    let owner = root.join(accumulation_sample::TARGET);
    let before = std::fs::read_to_string(&owner).unwrap();
    let query = json!({"owner":accumulation_sample::OWNER,"allKinds":true});
    let all = call(
        root,
        &["call", "metadata.create_schema", "--lang", "en"],
        Some(&query),
        true,
    );
    assert_eq!(
        all,
        call(
            root,
            &["call", "metadata.create_schema", "--lang", "ru"],
            Some(&query),
            true
        )
    );
    assert_eq!(all["result"]["availableKinds"], json!(["resource"]));
    assert_eq!(all["result"]["referencesById"], json!({}));
    let explicit = call(
        root,
        &["call", "metadata.create_schema"],
        Some(&json!({"owner":accumulation_sample::OWNER,"kind":"resource"})),
        true,
    );
    assert_eq!(explicit["result"]["snapshot"], all["result"]["snapshot"]);
    assert_eq!(
        explicit["result"]["capabilities"]["numberQualifiers"],
        json!([{"digits":15,"fractionDigits":2,"nonNegative":false}])
    );
    let request = accumulation_sample::request(&all["result"]["snapshot"]);
    accumulation_sample::with_direct_markers(root, || {
        let blocked = call(
            root,
            &["call", "metadata.create_schema"],
            Some(&query),
            true,
        );
        assert_eq!(blocked["result"]["availableKinds"], json!([]));
        assert_eq!(blocked["result"]["writable"], false);
    });
    let forbidden = call(
        root,
        &["call", "metadata.add_preview"],
        Some(&json!({"request":request})),
        false,
    );
    assert_eq!(forbidden["error"]["kind"], "creation_input_invalid");
    for input in [
        json!({"request":request}),
        json!({"request":{"schemaVersion":1,"request":{
            "operation":"create","kind":"Resource","name":"NewAmount",
            "parent":accumulation_sample::OWNER}}}),
    ] {
        let rejected = call(
            root,
            &["call", "metadata.create_preview"],
            Some(&input),
            false,
        );
        assert!(rejected["error"]["kind"].is_string());
        assert_eq!(std::fs::read_to_string(&owner).unwrap(), before);
    }
}

#[path = "fixtures/accumulation-dimension/mod.rs"]
mod dimension_sample;

#[test]
fn tools_accumulation_dimension_uses_only_the_typed_reviewed_plan() {
    for profile in dimension_sample::PROFILES
        .iter()
        .chain(&dimension_sample::ENUM_PROFILES)
    {
        check_accumulation_dimension(profile);
    }
}

fn check_accumulation_dimension(profile: &dimension_sample::Profile) {
    use dimension_sample::TARGET;
    let owner = profile.owner;
    let dir = support::TestDir::new();
    let root = &dir.0;
    profile.populate(root);
    let list = call(root, &["list"], None, true);
    let discover = |lang: &str, input: &Value| {
        call(
            root,
            &["call", "metadata.create_schema", "--lang", lang],
            Some(input),
            true,
        )
    };
    let narrow = json!({"owner":owner,"kind":"dimension"});
    let full = json!({"owner":owner,"allKinds":true});
    let single = discover("en", &narrow);
    let all = discover("ru", &full);
    assert_eq!(single, discover("ru", &narrow));
    assert_eq!(all, discover("en", &full));
    assert_eq!(single["result"]["writable"], true);
    profile.assert_schema(&single["result"], &all["result"]);
    let name = "metadata.add_preview";
    let args = json!({"request":profile.request(&single["result"]["snapshot"])});
    let preview = call(root, &["call", name, "--lang", "ru"], Some(&args), true);
    let expected = profile.expected_output(root, &preview["result"]);
    if profile.target == TARGET {
        dimension_sample::invalid_namespaces(profile, root, &preview["result"], |forged, kind| {
            let single = discover("en", &narrow);
            let all = discover("ru", &full);
            dimension_sample::assert_blocked(&single["result"], &all["result"]);
            assert_eq!(all["result"]["availableKinds"], json!(["resource"]));
            let current = json!({"request":profile.request(&single["result"]["snapshot"])});
            let error = call(root, &["call", name], Some(&current), false);
            assert_eq!(error["error"]["kind"], kind);
            let apply = ["call", "metadata.add_apply", "--allow-write"];
            let stale = call(root, &apply, Some(&json!({"plan":preview})), false);
            assert_eq!(stale["error"]["kind"], kind);
            let rebound = json!({"plan":{"schema_version":1,"result":forged}});
            assert_eq!(call(root, &apply, Some(&rebound), false), error);
        });
    }
    let mut wrong = args.clone();
    wrong["request"]["request"]["kind"] = json!("resource");
    call(root, &["call", name], Some(&wrong), false);
    let object = call(
        root,
        &["call", "metadata.create_preview"],
        Some(&args),
        false,
    );
    assert_eq!(object["error"]["kind"], "object_input_invalid");
    if profile.target == dimension_sample::ENUM_TARGET {
        check_stale_enum_plan(root, profile, &preview);
    }
    let mut forged = preview.clone();
    forged["result"]["changes"][0]["replacement"] = json!("unreviewed");
    call(
        root,
        &["call", "metadata.add_apply", "--allow-write"],
        Some(&json!({"plan":forged})),
        false,
    );
    profile.assert_files(root, None);
    let applied = workflow::apply_reviewed(root, &list, name, &args, &preview);
    assert_eq!(
        applied["result"]["uuid"],
        preview["result"]["prepared"]["identity"]["uuid"]
    );
    profile.assert_files(root, Some(&expected));
    let replay = call(
        root,
        &["call", "metadata.add_apply", "--allow-write"],
        Some(&json!({"plan":preview})),
        false,
    );
    assert_eq!(replay["error"]["kind"], "property_conflict");
    profile.assert_files(root, Some(&expected));
}

fn check_stale_enum_plan(
    root: &std::path::Path,
    profile: &dimension_sample::Profile,
    preview: &Value,
) {
    let path = root.join(profile.target_file);
    let original = std::fs::read_to_string(&path).unwrap();
    let changed = original.replace("<Name>Второе</Name>", "<Name>Третье</Name>");
    assert_ne!(changed, original);
    std::fs::write(&path, &changed).unwrap();
    let stale = |lang: &str| {
        call(
            root,
            &[
                "call",
                "metadata.add_apply",
                "--allow-write",
                "--lang",
                lang,
            ],
            Some(&json!({"plan":preview})),
            false,
        )
    };
    let refusal = stale("en");
    assert_eq!(refusal["error"]["kind"], "property_conflict");
    assert_eq!(refusal, stale("ru"));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), changed);
    std::fs::write(path, original).unwrap();
    profile.assert_files(root, None);
}

// Ordinary references remain CLI-only even for a valid plan. Exercise Tools
// property editing on the new field after direct creation.
fn add_document_reference_via_cli(root: &std::path::Path, locale: &str, target: &str) {
    let before = property_sample::files(root);
    let schema = call(
        root,
        &["call", "metadata.create_schema", "--lang", locale],
        Some(&json!({"owner":"document:Sale"})),
        true,
    );
    assert!(schema["result"]["requestSchemas"].get("add").is_none());
    let request = json!({"schemaVersion":1,"request":{
        "owner":"document:Sale","snapshot":schema["result"]["snapshot"],"kind":"attribute",
        "name":"NewReference","types":[{"kind":"reference","object":target}]}});
    let add = |args: &[&str], input: &Value| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_eska"));
        command
            .current_dir(root)
            .args([
                "--lang",
                locale,
                "metadata",
                "add",
                "--no-input",
                "--format",
                "json",
            ])
            .args(args);
        invoke(&mut command, Some(input), true)
    };
    let plan = add(&["--input", "-", "--dry-run"], &request);
    let insertion = plan["result"]["changes"][0]["replacement"]
        .as_str()
        .unwrap();
    let catalog = target == "catalog:Goods";
    let reference = if catalog {
        "CatalogRef.Goods"
    } else {
        "DocumentRef.Sale"
    };
    assert!(insertion.contains(&format!("<v8:Type>cfg:{reference}</v8:Type>")));
    assert_eq!(insertion.contains("<ChoiceParameterLinks/>"), catalog);
    assert_eq!(
        insertion.matches("<Indexing>DontIndex</Indexing>").count(),
        1
    );
    assert!(insertion.find("</FillChecking>").unwrap() < insertion.find("<Indexing>").unwrap());
    assert_eq!(property_sample::files(root), before);
    for (tool, key, input) in [
        ("metadata.add_preview", "request", &request),
        ("metadata.add_apply", "plan", &plan),
    ] {
        let mut args = vec!["call", tool, "--lang", locale];
        if key == "plan" {
            args.push("--allow-write");
        }
        let rejected = call(root, &args, Some(&json!({key:input})), false);
        assert_eq!(rejected["error"]["kind"], "creation_input_invalid");
        assert_eq!(rejected["error"]["details"]["field"], key);
        assert_eq!(rejected["error"]["details"]["reason"], "invalid_request");
        assert_eq!(property_sample::files(root), before);
    }
    let applied = add(&["--plan", "-"], &plan);
    assert_eq!(
        applied["result"]["snapshot"],
        plan["result"]["prepared"]["expectedOutputSnapshot"]
    );
}

#[test]
fn tools_direct_document_attribute_exposes_indexing_in_both_locales() {
    for locale in ["ru", "en"] {
        let stand = property_sample::fixture();
        let root = &stand.0;
        let owner = root.join("src/Documents/Sale.xml");
        add_document_reference_via_cli(root, locale, "document:Sale");
        let created = std::fs::read_to_string(&owner).unwrap();
        let view = call(
            root,
            &["call", "metadata.inspect", "--lang", locale],
            Some(&json!({"objectId":"document:Sale/attribute:NewReference"})),
            true,
        );
        let editing = &view["result"]["editing"];
        let field = editing["fields"]
            .as_array()
            .unwrap()
            .iter()
            .find(|field| field["schema"]["domain"] == "Indexing")
            .unwrap();
        assert_eq!(field["value"], "DontIndex");
        let edit = json!({"request":{"schemaVersion":1,"objectId":"document:Sale/attribute:NewReference",
            "snapshot":editing["snapshot"],"path":field["path"],"change":{"kind":"text","value":"Index"}}});
        let preview = call(
            root,
            &["call", "metadata.property_preview", "--lang", locale],
            Some(&edit),
            true,
        );
        assert_eq!(preview["result"]["changes"].as_array().unwrap().len(), 1);
        assert_eq!(std::fs::read_to_string(&owner).unwrap(), created);
        call(
            root,
            &[
                "call",
                "metadata.property_apply",
                "--allow-write",
                "--lang",
                locale,
            ],
            Some(&edit),
            true,
        );
        assert_eq!(
            std::fs::read_to_string(&owner).unwrap(),
            created.replace(
                "<Indexing>DontIndex</Indexing>",
                "<Indexing>Index</Indexing>"
            )
        );
    }
}

#[test]
fn tools_direct_catalog_reference_accepts_the_first_choice_link_after_cli_creation() {
    for locale in ["ru", "en"] {
        let stand = choice_creation::fixture();
        let root = &stand.0;
        add_document_reference_via_cli(root, locale, "catalog:Goods");
        let created = property_sample::files(root);
        let id = "document:Sale/attribute:NewReference";
        let inspect = || {
            call(
                root,
                &["call", "metadata.inspect", "--lang", locale],
                Some(&json!({"objectId":id})),
                true,
            )
        };
        let view = inspect();
        let editing = &view["result"]["editing"];
        let path = &editing["choiceLinkList"];
        assert_eq!(path[0]["key"]["name"], "ChoiceParameterLinks");
        let mut query = json!({"request":{"schemaVersion":1,"objectId":id,"path":path}});
        let sources = call(
            root,
            &["call", "metadata.property_choices", "--lang", locale],
            Some(&query),
            true,
        );
        let choices = sources["result"]["choices"].as_array().unwrap();
        assert_eq!(choices.len(), 1);
        assert_eq!(choices[0]["value"], "Document.Sale.Attribute.Source");
        query["request"]["snapshot"] = editing["snapshot"].clone();
        query["request"]["change"] = json!({"kind":"addChoiceLink",
            "name":"Отбор.Group","source":choices[0]["value"]});
        let preview = call(
            root,
            &["call", "metadata.property_preview", "--lang", locale],
            Some(&query),
            true,
        );
        assert_eq!(preview["result"]["changes"].as_array().unwrap().len(), 1);
        assert_eq!(property_sample::files(root), created);
        let apply = [
            "call",
            "metadata.property_apply",
            "--allow-write",
            "--lang",
            locale,
        ];
        call(root, &apply, Some(&query), true);
        let linked = property_sample::files(root);
        let xml = std::fs::read_to_string(root.join("src/Documents/Sale.xml")).unwrap();
        assert!(xml.contains("<xr:Name>Отбор.Group</xr:Name>"));
        assert!(xml.contains("<xr:ValueChange>DontChange</xr:ValueChange>"));
        let stale = call(root, &apply, Some(&query), false);
        assert_eq!(stale["error"]["kind"], "property_conflict");
        assert_eq!(property_sample::files(root), linked);

        let view = inspect();
        let editing = &view["result"]["editing"];
        let mode = editing["fields"]
            .as_array()
            .unwrap()
            .iter()
            .find(|field| field["schema"]["domain"] == "LinkedValueChangeMode")
            .unwrap();
        assert_eq!(mode["value"], "DontChange");
        let clear = json!({"request":{"schemaVersion":1,"objectId":id,
            "snapshot":editing["snapshot"],"path":mode["path"],
            "change":{"kind":"text","value":"Clear"}}});
        call(root, &apply, Some(&clear), true);
        assert_eq!(
            std::fs::read_to_string(root.join("src/Documents/Sale.xml")).unwrap(),
            xml.replace(">DontChange<", ">Clear<")
        );
    }
}
