use super::{Client, Value, fs, json, support};

fn fixture(build: Option<&str>, target_version: &str) -> support::TestDir {
    let dir = support::TestDir::new();
    let src = dir.0.join("src");
    fs::create_dir_all(src.join("Documents/Sale/Forms/Card/Ext")).unwrap();
    let build = build.map_or_default(|version| format!("[build]\nplatform_version='{version}'\n"));
    let config = format!("[project]\ntype='configuration'\n{build}");
    fs::write(dir.0.join("eska.toml"), config).unwrap();
    for (path, tag, name, uuid, version, properties, children) in [
        (
            "Configuration.xml",
            "Configuration",
            "Demo",
            "11111111-1111-4111-8111-111111111111",
            "2.20",
            "",
            "<Document>Sale</Document>",
        ),
        (
            "Documents/Sale.xml",
            "Document",
            "Sale",
            "22222222-2222-4222-8222-222222222222",
            target_version,
            "",
            "<Form>Card</Form>",
        ),
        (
            "Documents/Sale/Forms/Card.xml",
            "Form",
            "Card",
            "33333333-3333-4333-8333-333333333333",
            "2.20",
            "<FormType>Managed</FormType>",
            "",
        ),
    ] {
        fs::write(src.join(path), format!("<MetaDataObject xmlns='http://v8.1c.ru/8.3/MDClasses' version='{version}'><{tag} uuid='{uuid}'><Properties><Name>{name}</Name>{properties}</Properties><ChildObjects>{children}</ChildObjects></{tag}></MetaDataObject>")).unwrap();
    }
    fs::write(
        src.join("Documents/Sale/Forms/Card/Ext/Form.xml"),
        "<Form xmlns='http://v8.1c.ru/8.3/xcf/logform' version='2.22'><ChildItems/></Form>",
    )
    .unwrap();
    dir
}

fn connect(client: &mut Client, dir: &support::TestDir, minor: u32, writable: bool) -> Value {
    client.request("initialize", &json!({"apiVersion":{"major":1,"minor":minor},"client":{"name":"xml-context-test","version":"1"},"allowPropertyEdits":writable}));
    let opened = client.request("workspace/open", &json!({"start":{"value":dir.0,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false}));
    let project = &opened["projects"][0];
    json!({"sessionId":opened["sessionId"],"projectId":project["projectId"],"generation":project["generation"]})
}

fn assert_context(value: &Value, minor: u32, target: &str, origin: &str) {
    if minor == 133 {
        assert!(value.get("xmlContext").is_none(), "{value}");
    } else {
        let context = &value["xmlContext"];
        assert_eq!(context["rootXmlVersion"], "2.20", "{value}");
        assert_eq!(context["targetXmlVersion"], target, "{value}");
        assert_eq!(context["mixedXml"], target != "2.20", "{value}");
        assert_eq!(context["profileOrigin"], origin, "{value}");
    }
}

#[test]
fn schema_xml_context_respects_minor_profile_origin_and_read_only_permissions() {
    for (minor, writable, build, origin, target) in [
        (133, true, Some("8.3.27.2342"), "configured", "2.20"),
        (134, false, Some("8.3.27.2342"), "configured", "2.21"),
        (134, true, None, "fallbackMissing", "2.20"),
        (134, true, Some("8.9.1.1"), "fallbackUnknown", "2.21"),
    ] {
        let dir = fixture(build, target);
        let mut client = Client::new(&dir.0, "en");
        let context = connect(&mut client, &dir, minor, writable);
        for (method, key, id, expected) in [
            ("metadata/objectSchema", "parent", "document:Sale", target),
            ("metadata/creationSchema", "owner", "document:Sale", target),
            (
                "metadata/formEditSchema",
                "form",
                "document:Sale/form:Card",
                "2.22",
            ),
        ] {
            let mut args = context.clone();
            args[key] = json!(id);
            let schema = client.request(method, &args);
            assert_context(&schema, minor, expected, origin);
            if !writable {
                if method == "metadata/objectSchema" {
                    assert_eq!(schema["operations"], json!([]));
                } else {
                    assert_eq!(schema["writable"], false);
                }
            }
        }
        if !writable {
            for method in [
                "metadata/applyObject",
                "metadata/create",
                "metadata/applyFormEdit",
            ] {
                assert_eq!(
                    client.response(method, &context)["error"]["data"]["kind"],
                    "property_read_only"
                );
            }
        }
        client.finish();
    }
}

#[test]
fn object_property_discovery_is_additive_and_matches_preview_validation() {
    use eska_project_core::project::metadata_model::MetadataKind;

    let dir = fixture(Some("8.3.27.2342"), "2.20");
    for (minor, writable, locale) in [
        (133, true, "en"),
        (133, false, "ru"),
        (134, true, "ru"),
        (134, false, "en"),
    ] {
        let mut client = Client::new(&dir.0, locale);
        let context = connect(&mut client, &dir, minor, writable);
        let mut args = context.clone();
        args["kind"] = json!("CommonModule");
        let schema = client.request("metadata/objectSchema", &args);
        assert_eq!(schema.get("xmlContext").is_some(), minor >= 134);
        if minor >= 134 {
            assert_eq!(schema["xmlContext"]["rootXmlVersion"], "2.20");
            assert!(schema["xmlContext"]["targetXmlVersion"].is_null());
        }
        assert_eq!(
            schema["requestSchemas"]["create"]["properties"]["request"]["properties"]["kind"]["enum"],
            json!(MetadataKind::ALL)
        );
        if minor < 134 {
            assert!(schema["propertyCaptions"].get("Server").is_none());
            for field in ["allowedKinds", "allowedProperties", "propertyScope"] {
                assert!(schema.get(field).is_none(), "{schema}");
            }
        } else {
            assert_eq!(schema["allowedKinds"], schema["kinds"]);
            assert_eq!(
                schema["allowedProperties"]["Server"],
                json!({
                    "input":"propertyValues", "kind":"boolean",
                    "values":["true","false","1","0"],
                    "default":"true", "required":false,
                })
            );
            assert_eq!(
                schema["propertyScope"],
                json!({"operation":"create","template":null,"coverage":"partial"})
            );
        }
        if writable {
            let mut preview_args = context;
            preview_args["request"] = json!({
                "operation":"create", "kind":"CommonModule", "name":"Discovery",
                "propertyValues":{"Server":"true"},
            });
            let preview = client.request("metadata/previewObject", &preview_args);
            assert_eq!(preview["objectId"], "common-module:Discovery");
            assert_eq!(
                preview["prepared"]["request"]["propertyValues"]["Server"],
                "true"
            );
            for (property, reason) in [
                ("Invented", "unsupported_property"),
                ("Name", "structural_property"),
                ("uuid", "structural_property"),
            ] {
                preview_args["request"]["propertyValues"] = json!({property:"true"});
                let response = client.response("metadata/previewObject", &preview_args);
                let error = &response["error"]["data"];
                assert_eq!(error["kind"], "object_invalid", "{response}");
                assert_eq!(
                    error["details"],
                    json!({"field":"propertyValues","reason":reason}),
                    "{response}"
                );
            }
        } else {
            assert_eq!(schema["operations"], json!([]));
            assert!(schema["requestSchemas"].get("create-module").is_none());
        }
        client.finish();
        assert!(!dir.0.join("src/CommonModules/Discovery.xml").exists());
    }
}

#[test]
fn form_property_contract_matches_schema_draft_and_replayed_request() {
    const XML: &str = include_str!("../fixtures/form-properties.xml");
    let dir = fixture(None, "2.20");
    let path = dir.0.join("src/Documents/Sale/Forms/Card/Ext/Form.xml");
    fs::write(&path, XML).unwrap();
    let form = "document:Sale/form:Card";
    for (minor, writable, locale) in [
        (59, true, "en"),
        (116, true, "ru"),
        (133, true, "ru"),
        (134, false, "en"),
        (134, true, "ru"),
    ] {
        let mut client = Client::new(&dir.0, locale);
        let context = connect(&mut client, &dir, minor, writable);
        let mut args = context.clone();
        args["form"] = json!(form);
        let schema = client.request("metadata/formEditSchema", &args);
        assert_eq!(schema["writable"], writable);
        assert_eq!(schema.get("xmlContext").is_some(), minor >= 134);
        let table = &schema["nodes"][1];
        let fields = &table["properties"];
        let mut visible = fields[5]["property"].clone();
        visible["value"]["Text"] = json!("false");
        let mut edit = context.clone();
        edit["includeDraft"] = json!(true);
        edit["request"] = json!({"form":form,"snapshot":schema["snapshot"],"operations":[
            {"kind":"setProperty","target":table["target"],"property":visible}
        ]});
        let preview = client.request("metadata/previewFormEdit", &edit);
        let draft = &preview["draft"]["nodes"][1]["properties"];
        assert_eq!(draft[5]["property"]["value"]["Text"], "false");
        for rows in [fields, draft] {
            assert_eq!(rows[5]["writable"], writable);
            assert!(rows[5].get("reason").is_none());
            for field in &rows.as_array().unwrap()[..5] {
                assert_eq!(field["writable"], false);
                if minor < 134 {
                    assert!(field.get("reason").is_none());
                } else {
                    assert_eq!(field["reason"], "unverified_property");
                }
            }
        }
        for op in [
            json!({"kind":"removeProperty","target":table["target"],"key":fields[0]["property"]["key"]}),
            json!({"kind":"setProperty","target":table["target"],"property":{
                "key":fields[4]["property"]["key"],"qualifiers":[],"value":{"Text":"false"}
            }}),
        ] {
            edit["request"]["operations"][0] = op;
            let response = client.response("metadata/previewFormEdit", &edit);
            let error = &response["error"]["data"];
            assert_eq!(error["kind"], "form_invalid");
            assert_eq!(
                error["details"],
                json!({"field":"property","reason":"unverified_property"})
            );
            let mut apply = context.clone();
            apply["prepared"] = preview["prepared"].clone();
            apply["prepared"]["request"] = edit["request"].clone();
            let response = client.response("metadata/applyFormEdit", &apply);
            let error = &response["error"]["data"];
            if writable {
                assert_eq!(error["kind"], "form_invalid");
                assert_eq!(error["details"]["reason"], "unverified_property");
            } else {
                assert_eq!(error["kind"], "property_read_only");
            }
        }
        client.finish();
        assert_eq!(fs::read_to_string(&path).unwrap(), XML);
    }
}

#[test]
fn unsupported_queue_includes_xml_context_since_minor_134() {
    let dir = fixture(Some("8.3.27.2342"), "2.20");
    for minor in [133, 134] {
        let mut client = Client::new(&dir.0, "en");
        let mut args = connect(&mut client, &dir, minor, true);
        args["kind"] = json!("Queue");
        let response = client.response("metadata/objectSchema", &args);
        let error = &response["error"]["data"];
        assert_eq!(error["kind"], "object_unsupported");
        if minor == 133 {
            assert_eq!(error["details"], json!({"metadataKind":"Queue"}));
        } else {
            assert_eq!(error["details"]["xmlContext"]["rootXmlVersion"], "2.20");
            assert_eq!(
                error["details"]["xmlContext"]["targetXmlStatus"],
                "unavailable"
            );
        }
        client.finish();
    }
}
