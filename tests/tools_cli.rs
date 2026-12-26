use serde_json::{Value, json};
use std::{
    io::Write as _,
    process::{Command, Stdio},
};

fn call(root: &std::path::Path, args: &[&str], input: Option<&Value>, success: bool) -> Value {
    let mut child = Command::new(env!("CARGO_BIN_EXE_eska"))
        .args(["--project-dir"])
        .arg(root)
        .arg("tools")
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    if let Some(input) = input {
        child
            .stdin
            .take()
            .unwrap()
            .write_all(&serde_json::to_vec(input).unwrap())
            .unwrap();
    }
    let output = child.wait_with_output().unwrap();
    assert_eq!(
        output.status.success(),
        success,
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
    assert_eq!(tools.len(), 14);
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

#[path = "fixtures/property-discovery/mod.rs"]
mod property_sample;
mod support;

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
    edit_catalog_comment(&root);
    create_and_edit_document_form(&root, &schema["result"]["requestSchemas"]["form-edit"]);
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

fn edit_catalog_comment(root: &std::path::Path) {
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
    assert_eq!(
        call(
            root,
            &["call", "metadata.property_preview"],
            Some(&change),
            true
        )["result"]["changed"],
        true
    );
    assert_eq!(std::fs::read(&catalog).unwrap(), bytes);
    assert_eq!(
        call(
            root,
            &["call", "metadata.property_apply"],
            Some(&change),
            false
        )["error"]["kind"],
        "write_flag_required"
    );
    call(
        root,
        &["call", "metadata.property_apply", "--allow-write"],
        Some(&change),
        true,
    );
    assert!(
        std::fs::read_to_string(&catalog)
            .unwrap()
            .contains("Для проверки Tools")
    );
}

fn create_and_edit_document_form(root: &std::path::Path, object_contract: &Value) {
    for (kind, name, parent) in [
        ("Document", "Заявка", None),
        ("Form", "Карточка", Some("document:Заявка")),
    ] {
        let mut request = json!({"operation":"create","kind":kind,"name":name});
        if let Some(parent) = parent {
            request["parent"] = json!(parent);
        }
        let preview = call(
            root,
            &["call", "metadata.create_preview"],
            Some(&json!({"request":{"schemaVersion":1,"request":request}})),
            true,
        );
        call(
            root,
            &["call", "metadata.create_apply", "--allow-write"],
            Some(&json!({"plan":preview})),
            true,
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
    let change = json!({"request":{"schemaVersion":1,"request":{
        "form":form,"snapshot":schema["result"]["snapshot"],
        "operations":[{"kind":"addElement","parent":{"kind":"root"},
                        "element":{"kind":"UsualGroup","name":"Основное"}}]
    }}});
    let path = root.join("src/Documents/Заявка/Forms/Карточка/Ext/Form.xml");
    let before = std::fs::read(&path).unwrap();
    let preview = call(
        root,
        &["call", "metadata.form_preview"],
        Some(&change),
        true,
    );
    assert_eq!(std::fs::read(&path).unwrap(), before);
    assert_eq!(
        call(
            root,
            &["call", "metadata.form_apply"],
            Some(&json!({"plan":preview})),
            false
        )["error"]["kind"],
        "write_flag_required"
    );
    call(
        root,
        &["call", "metadata.form_apply", "--allow-write"],
        Some(&json!({"plan":preview})),
        true,
    );
    assert!(std::fs::read_to_string(&path).unwrap().contains("Основное"));
    check_opaque_form_property(root, &path, form);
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
    let table = &schema["nodes"][1];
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
    for (mode, period, main, supported) in [
        ("Independent", "Day", false, true),
        ("Independent", "Day", true, true),
        ("Independent", "Month", true, true),
        ("Independent", "Second", false, true),
        ("RecorderSubordinate", "Day", false, true),
        ("RecorderSubordinate", "RecorderPosition", false, true),
        ("RecorderSubordinate", "RecorderPosition", true, false),
        ("Independent", "Month", false, false),
        ("Independent", "Quarter", true, false),
        ("Independent", "Year", true, false),
        ("Independent", "Second", true, false),
        ("RecorderSubordinate", "Day", true, false),
        ("RecorderSubordinate", "Month", false, false),
    ] {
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
        let expected: &[(u8, u8, bool)] = match (mode, period, main) {
            ("Independent", "Day", true) => &[(10, 0, false)],
            ("Independent", "Month", true) => &[(5, 2, true)],
            ("Independent", "Second", false) => &[(10, 0, false), (15, 0, false), (25, 0, false)],
            ("RecorderSubordinate", "RecorderPosition", false) => &[(15, 2, false), (10, 4, true)],
            _ => &[],
        };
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
        }
        assert_eq!(std::fs::read_to_string(&owner).unwrap(), xml);
        assert_eq!(std::fs::read_to_string(&target).unwrap(), document);
    }
}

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
