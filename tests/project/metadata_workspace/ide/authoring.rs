//! Structural authoring shares source permissions and mutation acknowledgement rules over RPC.

use super::*;
use std::{fmt::Write, fs};

fn source() -> TestDir {
    let directory = TestDir::new();
    fixture(&directory.0, "configuration");
    fs::create_dir_all(directory.0.join("src/Ext")).unwrap();
    fs::write(
        directory.0.join("src/Ext/ParentConfigurations.bin"),
        "{6,0,0,0,0,0}",
    )
    .unwrap();
    directory
}

fn initialize(client: &mut Client, minor: u32, writable: bool) -> Value {
    client.ok("initialize",json!({"apiVersion":{"major":1,"minor":minor},"client":{"name":"authoring-test","version":"1"},"allowPropertyEdits":writable}))
}

#[test]
fn form_style_catalog_is_lazy_typed_and_locale_independent() {
    for locale in ["ru-RU", "en-US"] {
        let directory = source();
        let root = directory.0.join("src/Configuration.xml");
        let xml = fs::read_to_string(&root).unwrap().replace("</ChildObjects>",
            "<StyleItem>ProbeColor</StyleItem><StyleItem>ProbeFont</StyleItem><StyleItem>Unknown</StyleItem><StyleItem>MissingType</StyleItem></ChildObjects>");
        fs::write(&root, xml).unwrap();
        fs::create_dir(directory.0.join("src/StyleItems")).unwrap();
        for (name, kind) in [
            ("ProbeColor", "Color"),
            ("ProbeFont", "Font"),
            ("Unknown", "Border"),
            ("MissingType", ""),
        ] {
            let kind = if kind.is_empty() {
                String::new()
            } else {
                format!("<Type>{kind}</Type>")
            };
            let value = if name == "ProbeColor" {
                "<Value>#123456</Value>"
            } else {
                ""
            };
            fs::write(directory.0.join(format!("src/StyleItems/{name}.xml")), format!(
                "<MetaDataObject xmlns=\"http://v8.1c.ru/8.3/MDClasses\"><StyleItem uuid=\"11111111-1111-1111-1111-111111111111\"><Properties><Name>{name}</Name>{kind}{value}</Properties></StyleItem></MetaDataObject>"
            )).unwrap();
        }
        let mut client = Client::new(locale);
        // The additive selector follows includeTypes and works with the existing minor.
        initialize(&mut client, 52, true);
        let mut opened = client.open(&directory.0);
        let plan = client.ok(
            "metadata/previewObject",
            context(
                &opened,
                json!({"request":{
                    "operation":"create","kind":"CommonForm","name":"Styled"
                }}),
            ),
        );
        let created = client.ok(
            "metadata/applyObject",
            context(&opened, json!({"prepared":plan["prepared"]})),
        );
        opened["projects"][0]["generation"] = created["generation"].clone();
        let args = json!({"form":"common-form:Styled","includeStyleItems":true});
        let schema = client.ok("metadata/formEditSchema", context(&opened, args.clone()));
        assert_eq!(
            schema["styleItems"],
            json!([
                {"name":"ProbeColor","kind":"color","color":{"kind":"rgb","value":"#123456"}}, {"name":"ProbeFont","kind":"font"}
            ])
        );
        // A malformed unused style does not affect callers which do not request the catalog.
        fs::write(directory.0.join("src/StyleItems/ProbeFont.xml"), "<broken").unwrap();
        let default_schema = client.ok(
            "metadata/formEditSchema",
            context(&opened, json!({"form":"common-form:Styled"})),
        );
        assert!(default_schema.get("styleItems").is_none());
        let partial = client.ok("metadata/formEditSchema", context(&opened, args.clone()));
        assert_eq!(
            partial["styleItems"],
            json!([{"name":"ProbeColor","kind":"color","color":{"kind":"rgb","value":"#123456"}}])
        );
        let color_path = directory.0.join("src/StyleItems/ProbeColor.xml");
        let xml = fs::read_to_string(&color_path).unwrap().replace(
            "<Value>#123456</Value>",
            "<Value xmlns:web=\"http://v8.1c.ru/8.1/data/ui/colors/web\">web:Tomato</Value>",
        );
        fs::write(&color_path, xml).unwrap();
        let web = client.ok("metadata/formEditSchema", context(&opened, args));
        assert_eq!(
            web["styleItems"],
            json!([
                {"name":"ProbeColor","kind":"color","color":{"kind":"web","value":"Tomato"}}
            ])
        );
        if locale == "ru-RU" {
            let mut declarations = String::new();
            for index in 0..1025 {
                let name = format!("Additional{index:04}");
                write!(declarations, "<StyleItem>{name}</StyleItem>").unwrap();
                fs::write(directory.0.join(format!("src/StyleItems/{name}.xml")), format!(
                    "<MetaDataObject xmlns=\"http://v8.1c.ru/8.3/MDClasses\"><StyleItem><Properties><Name>{name}</Name><Type>Color</Type></Properties></StyleItem></MetaDataObject>"
                )).unwrap();
            }
            let xml = fs::read_to_string(&root)
                .unwrap()
                .replace("</ChildObjects>", &format!("{declarations}</ChildObjects>"));
            fs::write(&root, xml).unwrap();
            let large = client.ok(
                "metadata/formEditSchema",
                context(
                    &opened,
                    json!({"form":"common-form:Styled","includeStyleItems":true}),
                ),
            );
            assert_eq!(large["styleItems"].as_array().unwrap().len(), 1026);
        }
        client.finish();
    }
}

#[test]
fn object_and_form_authoring_negotiate_permissions_and_publish_invalidation() {
    for locale in ["ru-RU", "en-US"] {
        let directory = source();
        let mut client = Client::new(locale);
        let hello = initialize(&mut client, 49, true);
        assert_eq!(hello["capabilities"]["metadataObjects"]["enabled"], true);
        assert_eq!(hello["capabilities"]["formAuthoring"]["enabled"], true);
        let mut open = client.open(&directory.0);
        let schema = client.ok("metadata/objectSchema", context(&open, json!({})));
        assert!(
            schema["operations"]
                .as_array()
                .unwrap()
                .iter()
                .any(|item| item == "create")
        );
        let preview = client.ok(
            "metadata/previewObject",
            context(
                &open,
                json!({"request":{"operation":"create","kind":"CommonForm","name":"Authoring"}}),
            ),
        );
        assert_eq!(preview["objectId"], "common-form:Authoring");
        assert!(!directory.0.join("src/CommonForms/Authoring.xml").exists());
        assert!(
            preview["inputs"]
                .as_array()
                .unwrap()
                .iter()
                .any(|path| path["value"] == "Configuration.xml")
        );
        let applied = client.ok(
            "metadata/applyObject",
            context(&open, json!({"prepared":preview["prepared"]})),
        );
        assert!(
            client
                .events
                .iter()
                .any(|event| event["method"] == "metadata/changed"
                    && event["params"]["generation"] == applied["generation"])
        );
        open["projects"][0]["generation"] = applied["generation"].clone();
        let schema = client.ok(
            "metadata/formEditSchema",
            context(&open, json!({"form":applied["objectId"]})),
        );
        let request = json!({"form":applied["objectId"],"snapshot":schema["snapshot"],"operations":[{"kind":"addElement","parent":{"kind":"root"},"element":{"kind":"UsualGroup","name":"Totals"}}]});
        let plan = client.ok(
            "metadata/previewFormEdit",
            context(&open, json!({"request":request})),
        );
        let edited = client.ok(
            "metadata/applyFormEdit",
            context(&open, json!({"prepared":plan["prepared"]})),
        );
        assert_eq!(edited["assignedIds"], plan["assignedIds"]);
        assert_ne!(edited["generation"], applied["generation"]);
        open["projects"][0]["generation"] = edited["generation"].clone();
        let repeated = client.request(
            "metadata/applyFormEdit",
            context(&open, json!({"prepared":plan["prepared"]})),
        );
        assert_eq!(repeated["error"]["data"]["kind"], "property_conflict");
        client.finish();
    }
}

#[test]
fn authoring_never_writes_for_old_or_read_only_clients_and_hides_new_property_shapes() {
    let directory = source();
    for (minor, writable) in [(48, true), (49, false), (130, false)] {
        let mut client = Client::new("en-US");
        let hello = initialize(&mut client, minor, writable);
        let open = client.open(&directory.0);
        if minor == 48 {
            assert!(hello["capabilities"].get("metadataObjects").is_none());
            assert_eq!(
                client.request("metadata/objectSchema", context(&open, json!({})))["error"]["code"],
                -32601
            );
        } else {
            assert_eq!(hello["capabilities"]["metadataObjects"]["enabled"], false);
            assert_eq!(hello["capabilities"]["formAuthoring"]["enabled"], false);
            if minor == 130 {
                for key in ["formUseAlways", "formChoiceLinkSource", "formChoiceLinkAdd"] {
                    assert_eq!(hello["capabilities"][key], false);
                }
                for key in ["renameAttribute", "layout"] {
                    assert_eq!(hello["capabilities"]["formAuthoring"][key], false);
                }
            }
            let schema = client.ok("metadata/objectSchema", context(&open, json!({})));
            assert_eq!(schema["operations"], json!([]));
            for method in ["metadata/applyObject", "metadata/applyFormEdit"] {
                assert_eq!(
                    client.request(method, context(&open, json!({"prepared":{}})))["error"]["data"]
                        ["kind"],
                    "property_read_only"
                );
            }
        }
        client.ok(
            "metadata/creationSchema",
            context(&open, json!({"owner":"document:Продажа"})),
        );
        let schema = client.ok(
            "metadata/propertyEditing",
            context(&open, json!({"objectId":"document:Продажа"})),
        );
        let has_references = schema["fields"]
            .as_array()
            .unwrap()
            .iter()
            .any(|field| field["schema"]["kind"] == "references");
        assert_eq!(has_references, minor >= 49);
        client.finish();
    }
}

#[test]
fn module_creation_requires_new_writable_client_and_preserves_owner_identity() {
    let directory = source();
    fs::remove_file(directory.0.join("src/Ext/SessionModule.bsl")).unwrap();
    for (minor, writable) in [(49, true), (50, false), (50, true)] {
        let mut client = Client::new("ru-RU");
        initialize(&mut client, minor, writable);
        let open = client.open(&directory.0);
        let schema = client.ok("metadata/objectSchema", context(&open, json!({})));
        assert_eq!(
            schema.get("moduleOptions").is_some(),
            minor >= 50 && writable
        );
        let request = json!({"operation":"create-module","owner":open["projects"][0]["root"]["objectId"],"role":"session"});
        let preview = client.request(
            "metadata/previewObject",
            context(&open, json!({"request":request})),
        );
        if minor < 50 {
            assert!(preview.get("error").is_some());
        } else if writable {
            assert!(preview.get("error").is_none(), "{preview}");
            let plan = &preview["result"];
            let result = client.ok(
                "metadata/applyObject",
                context(&open, json!({"prepared":plan["prepared"]})),
            );
            assert_eq!(result["objectId"], request["owner"]);
            assert!(directory.0.join("src/Ext/SessionModule.bsl").is_file());
        } else {
            // Read-only clients can inspect a preview but cannot publish it.
            let plan = &preview["result"];
            let result = client.request(
                "metadata/applyObject",
                context(&open, json!({"prepared":plan["prepared"]})),
            );
            assert!(result.get("error").is_some());
            assert!(!directory.0.join("src/Ext/SessionModule.bsl").exists());
        }
        client.finish();
    }
}

#[test]
fn conditional_appearance_requires_minor_51_and_discovery_negotiates_editor() {
    let directory = source();
    let mut client = Client::new("ru-RU");
    let hello = initialize(&mut client, 51, true);
    assert_eq!(hello["capabilities"]["formAuthoring"]["interactive"], true);
    let opened = client.open(&directory.0);
    let preview = client.ok(
        "metadata/previewObject",
        context(
            &opened,
            json!({
                "request":{"operation":"create","kind":"CommonForm","name":"Conditional"}
            }),
        ),
    );
    client.ok(
        "metadata/applyObject",
        context(&opened, json!({"prepared":preview["prepared"]})),
    );
    client.finish();

    for minor in [50, 51, 52] {
        let mut client = Client::new("en-US");
        let hello = initialize(&mut client, minor, true);
        let capability = &hello["capabilities"]["formAuthoring"]["interactive"];
        assert_eq!(capability.as_bool(), (minor >= 51).then_some(true));
        assert_eq!(
            hello["capabilities"]["formAuthoring"]["listAppearance"].as_bool(),
            (minor >= 52).then_some(true)
        );
        let opened = client.open(&directory.0);
        let form = "common-form:Conditional";
        let schema = client.ok(
            "metadata/formEditSchema",
            context(&opened, json!({"form":form})),
        );
        assert_eq!(schema["conditionalAppearance"].is_object(), minor >= 51);
        assert_eq!(schema["dynamicListAppearance"].is_array(), minor >= 52);
        let object_schema = client.ok("metadata/objectSchema", context(&opened, json!({})));
        assert_eq!(
            schema["requestSchemas"]["form-edit"],
            object_schema["requestSchemas"]["form-edit"]
        );
        assert_eq!(
            object_schema["requestSchemas"]["form-edit"]["$defs"]["appearanceRule"].is_object(),
            minor >= 51
        );
        let response = client.request("metadata/previewFormEdit", context(&opened, json!({
            "request":{"form":form,"snapshot":schema["snapshot"],"operations":[{"kind":"setConditionalAppearance","rules":[]}]}
        })));
        if minor >= 51 {
            assert_eq!(response["result"]["changed"], false);
        } else {
            assert_eq!(response["error"]["code"], -32602);
        }
        let list = client.request("metadata/previewFormEdit", context(&opened, json!({
            "request":{"form":form,"snapshot":schema["snapshot"],"operations":[{"kind":"setListConditionalAppearance","attribute":"UnknownList","rules":[]}]}
        })));
        if minor < 52 {
            assert_eq!(list["error"]["code"], -32602);
        } else {
            assert_ne!(list["error"]["code"].as_i64(), Some(-32602));
        }
        client.finish();
    }
}

#[test]
fn form_type_catalog_preserves_serialized_hash_order_and_bilingual_captions() {
    let directory = source();
    let mut previous = None;
    for locale in ["ru-RU", "en-US"] {
        let mut client = Client::new(locale);
        initialize(&mut client, 52, true);
        let opened = client.open(&directory.0);
        let schema = client.ok("metadata/formEditSchema", context(&opened, json!({
            "form":"catalog:Контрагенты/form:ФормаЭлемента", "includeTypes":true, "ifTypeOptionsHash":null
        })));
        let options = &schema["typeOptions"];
        let serialized = options.to_string();
        assert_eq!(
            schema["typeOptionsHash"],
            eska_project_core::project::metadata_edit::snapshot(&serialized)
        );
        if let Some(first) = previous.replace(serialized) {
            assert_eq!(options.to_string(), first);
        }
        let choices = options["choices"].as_array().unwrap();
        let names: Vec<_> = choices
            .iter()
            .filter(|choice| choice["metadataKind"] == "catalog")
            .map(|choice| choice["key"]["name"].as_str().unwrap())
            .collect();
        assert_eq!(
            &names[..5],
            &[
                "CatalogObject.БезФайла",
                "CatalogRef.БезФайла",
                "CatalogSelection.БезФайла",
                "CatalogList.БезФайла",
                "CatalogManager.БезФайла"
            ]
        );
        let reference = choices
            .iter()
            .find(|choice| choice["key"]["name"] == "CatalogRef.Контрагенты")
            .unwrap();
        assert_eq!(reference["member"], "Type");
        for language in ["ru-RU", "en-US"] {
            assert!(
                reference["caption"][language]
                    .as_str()
                    .unwrap()
                    .ends_with(": Контрагенты")
            );
        }
        assert_ne!(reference["caption"]["ru-RU"], reference["caption"]["en-US"]);
        client.finish();
    }
}

#[test]
fn form_type_catalog_is_sent_again_only_when_its_contents_change() {
    let directory = source();
    let mut client = Client::new("ru-RU");
    initialize(&mut client, 52, true);
    let mut opened = client.open(&directory.0);
    let form = "catalog:Контрагенты/form:ФормаЭлемента";
    let schema = client.ok(
        "metadata/formEditSchema",
        context(&opened, json!({"form":form,"includeTypes":true})),
    );
    let catalog = |client: &mut Client, known: Value| {
        client.ok(
            "metadata/formEditSchema",
            context(
                &opened,
                json!({"form":form,"includeTypes":true,"ifTypeOptionsHash":known}),
            ),
        )
    };
    let initial = catalog(&mut client, Value::Null);
    assert_eq!(schema["typeOptions"], initial["typeOptions"]);
    assert!(schema.get("typeOptionsHash").is_none());
    let hash = initial["typeOptionsHash"].as_str().unwrap();
    assert_eq!(hash.len(), 64);
    let unchanged = catalog(&mut client, json!(hash));
    assert!(unchanged.get("typeOptions").is_none());
    assert_eq!(unchanged["typeOptionsHash"], hash);
    assert_eq!(unchanged["nodes"], initial["nodes"]);
    assert_eq!(
        catalog(&mut client, json!("outdated"))["typeOptions"],
        initial["typeOptions"]
    );
    let new_catalog = client.ok(
        "metadata/previewObject",
        context(
            &opened,
            json!({"request":{"operation":"create","kind":"Catalog","name":"CatalogProbe"}}),
        ),
    );
    let created_catalog = client.ok(
        "metadata/applyObject",
        context(&opened, json!({"prepared":new_catalog["prepared"]})),
    );
    opened["projects"][0]["generation"] = created_catalog["generation"].clone();
    let changed = client.ok(
        "metadata/formEditSchema",
        context(
            &opened,
            json!({"form":form,"includeTypes":true,"ifTypeOptionsHash":hash}),
        ),
    );
    assert_ne!(changed["typeOptionsHash"], hash);
    assert!(
        changed["typeOptions"]["choices"]
            .as_array()
            .unwrap()
            .iter()
            .any(|choice| choice["key"]["name"]
                .as_str()
                .is_some_and(|name| name.ends_with(".CatalogProbe")))
    );
    client.finish();
}

#[test]
fn saved_form_edits_replay_exact_bytes_and_respect_new_references() {
    let directory = source();
    let mut client = Client::new("ru-RU");
    let hello = initialize(&mut client, 52, true);
    assert_eq!(hello["capabilities"]["formAuthoring"]["history"], true);
    let mut opened = client.open(&directory.0);
    let form = "common-form:History";
    let plan = client.ok(
        "metadata/previewObject",
        context(
            &opened,
            json!({"request":{"operation":"create","kind":"CommonForm","name":"History"}}),
        ),
    );
    let created = client.ok(
        "metadata/applyObject",
        context(&opened, json!({"prepared":plan["prepared"]})),
    );
    opened["projects"][0]["generation"] = created["generation"].clone();
    let path = directory.0.join("src/CommonForms/History/Ext/Form.xml");
    let before = fs::read(&path).unwrap();
    let schema = client.ok(
        "metadata/formEditSchema",
        context(&opened, json!({"form":form,"includeTypes":true})),
    );
    assert!(
        schema["typeOptions"]["choices"]
            .as_array()
            .unwrap()
            .iter()
            .any(|choice| choice["key"]["name"] == "AnyRef" && choice["member"] == "TypeSet")
    );
    let plan = client.ok("metadata/previewFormEdit", context(&opened, json!({"request":{
        "form":form,"snapshot":schema["snapshot"],"operations":[{"kind":"addElement","parent":{"kind":"root"},"element":{"kind":"InputField","name":"HistoryField"}}]
    }})));
    let applied = client.ok(
        "metadata/applyFormEdit",
        context(&opened, json!({"prepared":plan["prepared"]})),
    );
    opened["projects"][0]["generation"] = applied["generation"].clone();
    let after = fs::read(&path).unwrap();
    let history = client.ok(
        "metadata/formEditHistory",
        context(&opened, json!({"form":form,"snapshot":applied["snapshot"]})),
    );
    assert_eq!(history["undo"], true);
    assert_eq!(history["redo"], false);

    let module = path.parent().unwrap().join("Form/Module.bsl");
    fs::create_dir_all(module.parent().unwrap()).unwrap();
    fs::write(
        &module,
        "Процедура Use()\n    Элементы.HistoryField.Видимость = Истина;\nКонецПроцедуры\n",
    )
    .unwrap();
    let undo = json!({"form":form,"snapshot":applied["snapshot"],"undo":true});
    let refused = client.request("metadata/replayFormEdit", context(&opened, undo.clone()));
    assert_eq!(refused["error"]["data"]["kind"], "form_references");
    assert_eq!(fs::read(&path).unwrap(), after);
    fs::remove_file(module).unwrap();

    let result = client.ok("metadata/replayFormEdit", context(&opened, undo.clone()));
    assert_eq!(result["snapshot"], schema["snapshot"]);
    assert_eq!(fs::read(&path).unwrap(), before);
    opened["projects"][0]["generation"] = result["generation"].clone();
    let result = client.ok(
        "metadata/replayFormEdit",
        context(
            &opened,
            json!({"form":form,"snapshot":result["snapshot"],"undo":false}),
        ),
    );
    opened["projects"][0]["generation"] = result["generation"].clone();
    assert_eq!(result["snapshot"], applied["snapshot"]);
    assert_eq!(fs::read(&path).unwrap(), after);

    let external = [after, b"\n".to_vec()].concat();
    fs::write(&path, &external).unwrap();
    let conflict = client.request("metadata/replayFormEdit", context(&opened, undo));
    assert_eq!(conflict["error"]["data"]["kind"], "property_conflict");
    assert_eq!(fs::read(path).unwrap(), external);
    client.finish();
}

#[test]
fn document_form_wizard_uses_one_reviewed_plan_for_default_and_payload() {
    let (directory, doc) = document_wizard_fixture();
    let mut client = Client::new("en-US");
    let hello = initialize(&mut client, 114, true);
    assert_eq!(hello["capabilities"]["documentFormWizard"], true);
    let mut opened = client.open(&directory.0);
    let schema = document_wizard_schema(&mut client, &opened, "card");
    assert_eq!(schema["supported"], true);
    assert_eq!(schema["defaultName"], "ФормаДокумента");
    assert_eq!(schema["defaultForm"], Value::Null);
    assert_eq!(
        document_wizard_keys(&schema),
        [
            "Number",
            "Date",
            "Клиент",
            "Строки.LineNumber",
            "Строки.Описание"
        ]
    );
    assert_eq!(schema["fields"][0]["caption"]["en-US"], "Number");
    for (preset, name, default, required_paths) in [
        (
            "card",
            "Карточка",
            "DefaultObjectForm",
            vec![
                "Объект.Номер",
                "Объект.Дата",
                "Объект.Клиент",
                "Объект.Строки",
                "Объект.Строки.НомерСтроки",
                "Объект.Строки.Описание",
            ],
        ),
        (
            "list",
            "СписокЗаявок",
            "DefaultListForm",
            vec!["Список", "Список.Дата", "Список.Номер", "Список.Клиент"],
        ),
    ] {
        opened = apply_reviewed_document_form(
            &mut client,
            opened,
            (&directory.0, &doc),
            (preset, name, default, &required_paths),
        );
    }
    for (fields, expected) in [
        (json!(["Number"]), Value::Null),
        (json!(["Unknown"]), json!("Document.Request.Form.Карточка")),
    ] {
        let request = json!({"operation":"create-document-form","owner":"document:Request","name":"Замена","preset":"card","fields":fields,"makeDefault":true,"expectedDefault":expected});
        let response = client.request(
            "metadata/previewObject",
            context(&opened, json!({"request":request})),
        );
        assert!(response.get("error").is_some(), "{response}");
    }
    let request = json!({"operation":"create-document-form","owner":"document:Request","name":"Замена","preset":"card","fields":["Number"],"makeDefault":true,"expectedDefault":"Document.Request.Form.Карточка"});
    let plan = client.ok(
        "metadata/previewObject",
        context(&opened, json!({"request":request})),
    );
    let before = fs::read_to_string(&doc).unwrap();
    let race = before.replace(
        "</Properties>",
        "<Comment>External edit</Comment></Properties>",
    );
    fs::write(&doc, &race).unwrap();
    let rejected = client.request(
        "metadata/applyObject",
        context(&opened, json!({"prepared":plan["prepared"]})),
    );
    assert!(rejected.get("error").is_some(), "{rejected}");
    assert_eq!(fs::read_to_string(&doc).unwrap(), race);
    assert!(
        !directory
            .0
            .join("src/Documents/Request/Forms/Замена.xml")
            .exists()
    );
    client.finish();

    let mut previous = Client::new("ru-RU");
    let hello = initialize(&mut previous, 113, true);
    assert!(hello["capabilities"]["documentFormWizard"].is_null());
    let opened = previous.open(&directory.0);
    let response = previous.request(
        "metadata/documentFormWizard",
        context(&opened, json!({"owner":"document:Request","preset":"card"})),
    );
    assert_eq!(response["error"]["code"], -32601);
    previous.finish();
}

fn document_wizard_fixture() -> (TestDir, std::path::PathBuf) {
    let directory = source();
    let config = directory.0.join("src/Configuration.xml");
    let xml = fs::read_to_string(&config)
        .unwrap()
        .replace("version=\"2.20\"", "version=\"2.22\"")
        .replace(
            "</Properties>",
            "<ScriptVariant>Russian</ScriptVariant></Properties>",
        )
        .replace(
            "</ChildObjects>",
            "<Document>Request</Document></ChildObjects>",
        );
    fs::write(config, xml).unwrap();
    let doc = directory.0.join("src/Documents/Request.xml");
    fs::create_dir_all(doc.parent().unwrap()).unwrap();
    let original = r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses" xmlns:v8="http://v8.1c.ru/8.1/data/core" xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:cfg="http://v8.1c.ru/8.1/data/enterprise/current-config" version="2.22"><Document uuid="aaaaaaaa-1111-1111-1111-111111111111"><Properties><Name>Request</Name></Properties><ChildObjects><Attribute uuid="22222222-2222-2222-2222-222222222222"><Properties><Name>Клиент</Name><Type><v8:Type>cfg:CatalogRef.Контрагенты</v8:Type></Type></Properties></Attribute><TabularSection uuid="33333333-3333-3333-3333-333333333333"><Properties><Name>Строки</Name></Properties><ChildObjects><Attribute uuid="44444444-4444-4444-4444-444444444444"><Properties><Name>Описание</Name><Type><v8:Type>xs:string</v8:Type></Type></Properties></Attribute></ChildObjects></TabularSection></ChildObjects></Document></MetaDataObject>"#;
    fs::write(&doc, original).unwrap();
    (directory, doc)
}

fn document_wizard_schema(client: &mut Client, opened: &Value, preset: &str) -> Value {
    client.ok(
        "metadata/documentFormWizard",
        context(opened, json!({"owner":"document:Request","preset":preset})),
    )
}

fn document_wizard_keys(schema: &Value) -> Vec<String> {
    schema["fields"]
        .as_array()
        .unwrap()
        .iter()
        .map(|field| field["key"].as_str().unwrap().to_owned())
        .collect()
}

fn apply_reviewed_document_form(
    client: &mut Client,
    mut opened: Value,
    (root, doc): (&std::path::Path, &std::path::Path),
    (preset, name, default, required_paths): (&str, &str, &str, &[&str]),
) -> Value {
    let schema = document_wizard_schema(client, &opened, preset);
    let before = fs::read(doc).unwrap();
    let request = json!({"operation":"create-document-form","owner":"document:Request","name":name,"preset":preset,"fields":document_wizard_keys(&schema),"makeDefault":true,"expectedDefault":null});
    let plan = client.ok(
        "metadata/previewObject",
        context(&opened, json!({"request":request})),
    );
    assert_eq!(plan["files"].as_array().unwrap().len(), 3);
    assert_eq!(fs::read(doc).unwrap(), before);
    let result = client.ok(
        "metadata/applyObject",
        context(&opened, json!({"prepared":plan["prepared"]})),
    );
    opened["projects"][0]["generation"] = result["generation"].clone();
    // Native watchers can notify Explorer about our own just-committed files
    // before any expansion or background indexing has rebuilt the ancestry.
    let sequence = if preset == "card" { "1" } else { "2" };
    client.send(
        &json!({"jsonrpc":"2.0","method":"workspace/didChangeFiles","params":{
            "sessionId":opened["sessionId"],"projectId":opened["projects"][0]["projectId"],
            "sequence":sequence,"paths":[{"value":"Documents/Request.xml","encoding":"utf-8"}]
        }}),
    );
    let current = client.ok("project/info", json!({"sessionId":opened["sessionId"]}));
    assert_ne!(
        current["projects"][0]["generation"],
        opened["projects"][0]["generation"]
    );
    opened = current;
    let object_id = &result["objectId"];
    let reveal = client.ok(
        "metadata/reveal",
        context(&opened, json!({"objectId":object_id})),
    );
    assert_eq!(
        reveal["ancestry"].as_array().unwrap().last(),
        Some(&json!({"kind":"object","objectId":object_id}))
    );
    let content =
        fs::read_to_string(root.join(format!("src/Documents/Request/Forms/{name}/Ext/Form.xml")))
            .unwrap();
    let parsed = roxmltree::Document::parse(&content).unwrap();
    assert_eq!(
        parsed
            .descendants()
            .filter(|n| n.is_element() && n.tag_name().name() == "DataPath")
            .filter_map(|n| n.text())
            .collect::<Vec<_>>(),
        required_paths
    );
    assert!(fs::read_to_string(doc).unwrap().contains(&format!(
        "<{default}>Document.Request.Form.{name}</{default}>"
    )));
    opened
}
