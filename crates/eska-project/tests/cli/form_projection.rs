use super::{TestDir, Value, fixture, fs, json, json_output, output, use_always_fixture_for_kind};
use eska_project_core::project::{metadata_edit::snapshot, source_lock::SourceLease};

const FORM: &str = "document:Sale/form:Card";

pub(super) fn check(root: &TestDir, form: &str, full: &Value) {
    assert!(full.get("projection").is_none());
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
    let bytes = format!("{}\n", json!({"schema_version":1,"result":expected}));
    for lang in ["ru", "en"] {
        let reply = output(
            root,
            lang,
            &["form-schema", "--form", form, "--section", "nodes"],
            None,
        );
        assert_eq!(reply.status.code(), Some(0));
        assert_eq!(reply.stderr, b"");
        assert_eq!(reply.stdout, bytes.as_bytes());
    }
}

#[test]
fn section_is_optional_localized_and_single_valued() {
    let root = fixture();
    use_always_fixture_for_kind(&root, "Document");
    for (lang, help) in [("ru", "Вернуть узлы"), ("en", "Return nodes")] {
        let usage = output(&root, lang, &["form-schema", "--help"], None);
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
            &["--section", "nodes", "--section", "nodes"],
            &["--type-owner="],
            &["--type-owner=document:Sale", "--section=nodes"],
            &["--type-owner=document:Sale", "--type-owner=document:Sale"],
        ] {
            let mut args = vec!["form-schema", "--form", FORM];
            args.extend_from_slice(flags);
            let reply = output(&root, lang, &args, None);
            assert_eq!(reply.status.code(), Some(2));
            assert_eq!(reply.stdout, b"");
            assert_ne!(reply.stderr, b"");
        }
        for extra in [
            &[][..],
            &["--section=nodes"][..],
            &["--type-owner=document:Sale"][..],
        ] {
            let mut args = vec!["form-schema", "--form", FORM];
            args.extend_from_slice(extra);
            let machine = json_output(&root, lang, &args, None, true);
            args.extend(["--format", "human"]);
            let human = output(&root, lang, &args, None);
            assert_eq!(human.status.code(), Some(0));
            assert_eq!(human.stderr, b"");
            let pretty = serde_json::to_string_pretty(&machine["result"]).unwrap();
            assert_eq!(
                String::from_utf8(human.stdout).unwrap(),
                format!("{pretty}\n")
            );
        }
    }
}

fn card_supplier_policy(rule: u8) -> String {
    let uuid = "11111111-1111-4111-8111-000000000099";
    format!(
        r#"{{6,0,1,{uuid},0,{uuid},"1.0","Vendor","Test",1,{rule},0,{uuid},{uuid},0,0,0,1,0,0,0,1,0,1,0,1,1,1,1}}"#
    )
}

#[test]
fn reads_recheck_the_exact_bytes_binding_target_and_permissions() {
    let root = fixture();
    let (owner, path, descriptor, _) = use_always_fixture_for_kind(&root, "Document");
    let xml = r#"<Form xmlns="http://v8.1c.ru/8.3/xcf/logform" version="2.20">
        <Events><Event name="OnOpen">Opened</Event></Events>
        <ChildItems><InputField name="First" id="5"><DataPath>Object.One</DataPath></InputField></ChildItems>
    </Form>"#;
    let read = |body: &str| {
        let reply = json_output(&root, "en", &["form-schema", "--form", FORM], None, true);
        let full = &reply["result"];
        check(&root, FORM, full);
        check_properties(
            &root,
            full,
            &json!({"target":{"kind":"element","id":5},"property":{"source":"property","name":"Visible"}}),
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), body);
        assert_eq!(full["snapshot"], snapshot(body));
        reply
    };
    fs::write(&path, xml).unwrap();
    let first = read(xml);
    let events = &first["result"]["nodes"][0]["properties"][0];
    assert_eq!(events["property"]["key"]["name"], "Events");
    assert_eq!(events["writable"], false);
    let spaced = format!("\u{feff}{}\r\n", xml.replace('\n', "\r\n"));
    fs::write(&path, &spaced).unwrap();
    let next = read(&spaced);
    assert_eq!(first["result"]["nodes"], next["result"]["nodes"]);
    assert_ne!(first["result"]["snapshot"], next["result"]["snapshot"]);
    let changed = xml
        .replace("First", "Replacement")
        .replace("Object.One", "Object.Two");
    fs::write(&path, &changed).unwrap();
    let live = read(&changed);
    let field = &live["result"]["nodes"][1];
    assert_eq!(field["target"], first["result"]["nodes"][1]["target"]);
    assert_eq!(field["name"], "Replacement");
    assert_eq!(
        field["properties"][0]["property"]["value"]["Text"],
        "Object.Two"
    );
    assert_eq!(live["result"]["writable"], true);
    let lease = SourceLease::acquire(&root.0, std::slice::from_ref(&path)).unwrap();
    let leased = read(&changed);
    drop(lease);
    let released = read(&changed);
    assert_eq!(released["result"], live["result"]);
    let permissions = fs::metadata(&path).unwrap().permissions();
    let mut locked = permissions.clone();
    locked.set_readonly(true);
    fs::set_permissions(&path, locked).unwrap();
    let protected = read(&changed);
    fs::set_permissions(&path, permissions).unwrap();
    assert_eq!(protected["result"]["writable"], false);
    assert_eq!(leased["result"], protected["result"]);
    assert_eq!(protected["result"]["snapshot"], live["result"]["snapshot"]);
    for node in protected["result"]["nodes"].as_array().unwrap() {
        assert!(
            node["properties"]
                .as_array()
                .unwrap()
                .iter()
                .all(|row| row["writable"] == false)
        );
    }
    let rules = root.0.join("src/Ext/ParentConfigurations.bin");
    fs::write(&rules, card_supplier_policy(0)).unwrap();
    let vendor_locked = read(&changed);
    assert_eq!(vendor_locked["result"], protected["result"]);
    fs::write(&rules, card_supplier_policy(1)).unwrap();
    assert_eq!(read(&changed)["result"], live["result"]);
    fs::write(&rules, "invalid supplier rules").unwrap();
    let restricted = read(&changed);
    assert_eq!(restricted["result"]["writable"], false);
    assert_eq!(restricted["result"]["nodes"], protected["result"]["nodes"]);
    fs::write(rules, "{6,0,0,0,0,0}").unwrap();
    let restored = read(&changed);
    assert_eq!(restored["result"], live["result"]);
    fs::write(&owner, descriptor.replace("2.20", "2.21")).unwrap();
    let mixed = read(&changed);
    assert_eq!(mixed["result"]["snapshot"], live["result"]["snapshot"]);
    assert_eq!(mixed["result"]["xmlContext"]["mixedXml"], true);
    assert_eq!(
        mixed["result"]["xmlContext"]["formOwnerXml"]["version"],
        "2.21"
    );
    fs::write(
        &owner,
        descriptor.replace("<Name>Sale</Name>", "<Name>Other</Name>"),
    )
    .unwrap();
    check_failure(&root, FORM);
    fs::write(owner, descriptor.replace("<Form>Card</Form>", "")).unwrap();
    check_failure(&root, FORM);
}

fn check_failure(root: &TestDir, form: &str) {
    let full = json_output(root, "ru", &["form-schema", "--form", form], None, false);
    assert!(full.get("result").is_none());
    for lang in ["ru", "en"] {
        let reply = json_output(
            root,
            lang,
            &["form-schema", "--form", form, "--section", "nodes"],
            None,
            false,
        );
        assert_eq!(reply, full);
        let types = json_output(
            root,
            lang,
            &[
                "form-schema",
                "--form",
                form,
                "--type-owner",
                "document:Sale",
            ],
            None,
            false,
        );
        assert_eq!(types, full);
        for selection in [
            json!({"target":{"kind":"root"}}),
            json!({"nodeKind":"InputField"}),
        ] {
            let mut request = selection;
            request["formId"] = json!(form);
            assert_eq!(properties(root, lang, &request, false), full);
        }
    }
}

#[test]
fn projection_keeps_form_validation_and_owner_resolution() {
    let root = fixture();
    let (_, path, _, _) = use_always_fixture_for_kind(&root, "Document");
    for form in ["document:Sale", "document:Sale/form:Missing"] {
        check_failure(&root, form);
    }
    for xml in [
        "<broken>",
        "<Form xmlns='http://v8.1c.ru/8.3/xcf/logform'><BaseForm/></Form>",
        "<Form xmlns='http://v8.1c.ru/8.3/xcf/logform'><ChildItems><InputField name='A' id='1'/><InputField name='B' id='1'/></ChildItems></Form>",
    ] {
        fs::write(&path, xml).unwrap();
        check_failure(&root, FORM);
        assert_eq!(fs::read_to_string(&path).unwrap(), xml);
    }
}

#[test]
fn type_owner_must_still_be_declared_even_when_form_and_descriptor_are_unchanged() {
    let root = fixture();
    use_always_fixture_for_kind(&root, "Document");
    let source = root.0.join("src");
    let path = source.join("Configuration.xml");
    let xml = fs::read_to_string(&path).unwrap();
    let read = |owner: &str, success| {
        json_output(
            &root,
            "en",
            &["form-schema", "--form", FORM, "--type-owner", owner],
            None,
            success,
        )
    };
    let original = read("catalog:Goods", true);
    fs::write(&path, xml.replace("<Catalog>Goods</Catalog>", "")).unwrap();
    assert!(source.join("Catalogs/Goods.xml").is_file());
    assert_eq!(
        read("document:Sale", true)["result"]["snapshot"],
        original["result"]["snapshot"]
    );
    assert_eq!(
        read("catalog:Goods", false)["error"]["kind"],
        "unknown_object"
    );
    fs::write(path, xml).unwrap();
    assert_eq!(read("catalog:Goods", true), original);
}

fn properties(root: &TestDir, lang: &str, request: &Value, success: bool) -> Value {
    json_output(
        root,
        lang,
        &["form-properties", "--input", "-", "--format", "json"],
        Some(request),
        success,
    )
}

fn check_properties(root: &TestDir, full: &Value, selection: &Value) -> Value {
    let mut request = selection.clone();
    request["formId"] = full["form"].clone();
    let first = properties(root, "ru", &request, true);
    assert_eq!(properties(root, "en", &request, true), first);
    let result = &first["result"];
    for key in [
        "schemaVersion",
        "form",
        "path",
        "snapshot",
        "xmlContext",
        "writable",
    ] {
        assert_eq!(result[key], full[key], "{key}");
    }
    assert_eq!(result["discoveryVersion"], 1);
    let kind = selection.get("target").map_or_else(
        || {
            assert!(result.get("node").is_none());
            selection["nodeKind"].clone()
        },
        |target| {
            let node = full["nodes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|node| &node["target"] == target)
                .unwrap();
            assert_eq!(&result["node"], node);
            node["kind"].clone()
        },
    );
    assert_eq!(result["nodeKind"], kind);
    let catalog = full["elementKinds"]
        .as_array()
        .unwrap()
        .iter()
        .chain(full["definitionKinds"].as_array().unwrap())
        .find(|entry| entry["kind"] == kind)
        .unwrap()["catalog"]
        .as_array()
        .unwrap();
    let expected: Vec<_> = catalog
        .iter()
        .filter(|field| {
            selection.get("property").is_none_or(|filter| {
                field["source"] == filter["source"] && field["name"] == filter["name"]
            })
        })
        .cloned()
        .collect();
    assert_eq!(result["catalog"], json!(expected));
    assert_eq!(result.get("property"), selection.get("property"));
    let mut captions = serde_json::Map::new();
    let mut choices = serde_json::Map::new();
    for field in &expected {
        let id = field["id"].as_str().unwrap();
        captions.insert(id.to_owned(), full["propertyCaptions"][id].clone());
        let mut values = serde_json::Map::new();
        for token in field["values"].as_array().unwrap() {
            let token = token.as_str().unwrap();
            if let Some(caption) = full["choiceCaptions"][id].get(token) {
                values.insert(token.to_owned(), caption.clone());
            }
        }
        if !values.is_empty() {
            choices.insert(id.to_owned(), Value::Object(values));
        }
        assert!(field.get("writable").is_none());
    }
    assert_eq!(result["propertyCaptions"], Value::Object(captions));
    assert_eq!(result["choiceCaptions"], Value::Object(choices));
    assert_eq!(
        result.as_object().unwrap().len(),
        11 + usize::from(selection.get("target").is_some())
            + usize::from(selection.get("property").is_some())
    );
    first
}

#[test]
fn scoped_properties_match_full_catalogs_nodes_and_exact_filters() {
    let root = fixture();
    let (_, path, _, _) = use_always_fixture_for_kind(&root, "Document");
    let xml = r#"<Form xmlns="http://v8.1c.ru/8.3/xcf/logform" xmlns:foreign="urn:foreign" version="2.20">
      <ChildItems><UsualGroup name="Group" id="1"><ChildItems>
        <InputField name="Field" id="5"><DataPath>Rows.N</DataPath><Visible>true</Visible><Visible>false</Visible><foreign:Visible>true</foreign:Visible></InputField>
        <Table name="Grid" id="6"><DataPath>Rows</DataPath></Table>
      </ChildItems></UsualGroup></ChildItems>
      <Attributes><Attribute name="Rows" id="1"><Columns><Column name="N" id="1"><Type/></Column></Columns></Attribute></Attributes>
      <Commands><Command name="Run" id="1"><Action>Handle</Action></Command></Commands>
      <Parameters><Parameter name="P"><KeyParameter>true</KeyParameter></Parameter></Parameters>
    </Form>"#;
    fs::write(&path, xml).unwrap();
    let full = json_output(&root, "en", &["form-schema", "--form", FORM], None, true);
    let full = &full["result"];
    for node in full["nodes"].as_array().unwrap() {
        check_properties(&root, full, &json!({"target":node["target"]}));
    }
    for kind in [
        "Form",
        "UsualGroup",
        "InputField",
        "Table",
        "Attribute",
        "Column",
        "Command",
        "Parameter",
    ] {
        check_properties(&root, full, &json!({"nodeKind":kind}));
        for (source, name) in [
            ("property", "Visible"),
            ("property", "TitleLocation"),
            ("property", "UserVisible"),
            ("kind", "Type"),
            ("property", "Type"),
            ("name", "Name"),
            ("qualifier", "name"),
            ("event", "OnOpen"),
            ("property", "UnknownField"),
            ("property", "visible"),
        ] {
            check_properties(
                &root,
                full,
                &json!({"nodeKind":kind,"property":{"source":source,"name":name}}),
            );
        }
    }
    for name in ["Visible", "TitleLocation", "UnknownField"] {
        let reply = check_properties(
            &root,
            full,
            &json!({"target":{"kind":"element","id":5},"property":{"source":"property","name":name}}),
        );
        let rows = reply["result"]["node"]["properties"].as_array().unwrap();
        let visible: Vec<_> = rows
            .iter()
            .filter(|row| row["property"]["key"]["name"] == "Visible")
            .collect();
        assert_eq!(visible.len(), 3);
        assert!(
            visible
                .iter()
                .any(|row| row["property"]["key"]["namespace"] == "urn:foreign")
        );
        assert!(
            visible
                .iter()
                .filter(|row| row["property"]["key"]["namespace"] != "urn:foreign")
                .all(|row| row["reason"] == "duplicate_property" && row["writable"] == false)
        );
        assert!(
            !rows
                .iter()
                .any(|row| row["property"]["key"]["name"] == "TitleLocation")
        );
    }
    assert_eq!(fs::read_to_string(&path).unwrap(), xml);
}

#[test]
fn scoped_properties_validate_target_existence_without_changing_source() {
    let root = fixture();
    let (_, path, _, _) = use_always_fixture_for_kind(&root, "Document");
    let before = fs::read(&path).unwrap();
    for target in [
        json!({"kind":"element","id":i64::MIN}),
        json!({"kind":"element","id":i64::MAX}),
        json!({"kind":"element","id":0}),
        json!({"kind":"attribute","name":"Missing"}),
        json!({"kind":"command","name":"Missing"}),
        json!({"kind":"parameter","name":"Missing"}),
    ] {
        let request = json!({"formId":FORM,"target":target});
        let ru = properties(&root, "ru", &request, false);
        assert_eq!(
            ru["error"],
            json!({"kind":"form_target_missing","details":{"target":target}})
        );
        assert_eq!(properties(&root, "en", &request, false), ru);
    }
    assert_eq!(fs::read(path).unwrap(), before);
}
