use super::{Client, fs, json, support};

#[path = "../../../../tests/fixtures/periodic-attribute/mod.rs"]
mod periodic_sample;

const MD: &str = "http://v8.1c.ru/8.3/MDClasses";
const OWNER: &str = "information-register:Codes";

#[test]
fn register_field_discovery_negotiates_and_validates_the_opt_in() {
    let stand = named_dimension_fixture();
    for minor in [134, 135] {
        let mut client = Client::new(&stand.0, "en");
        let init = client.request("initialize", &json!({"apiVersion":{"major":1,"minor":minor},"client":{"name":"register-discovery","version":"1"},"allowPropertyEdits":true}));
        assert_eq!(
            init["capabilities"]["registerFieldDiscovery"].as_bool(),
            (minor == 135).then_some(true)
        );
        let session = client.request("workspace/open", &json!({"start":{"value":stand.0,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false}));
        let project = &session["projects"][0];
        let args = json!({"sessionId":session["sessionId"],"projectId":project["projectId"],"generation":project["generation"],"owner":OWNER});
        let legacy = client.request("metadata/creationSchema", &args);
        assert_eq!(legacy["kinds"], json!(["resource"]));
        assert!(legacy.get("typeSets").is_none());
        for value in [
            json!(false),
            json!(true),
            json!(null),
            json!("true"),
            json!(1),
        ] {
            let mut query = args.clone();
            query["allKinds"] = value.clone();
            if minor == 134 || !value.is_boolean() {
                assert_eq!(
                    client.response("metadata/creationSchema", &query)["error"]["code"],
                    -32602
                );
            } else if value == false {
                assert_eq!(client.request("metadata/creationSchema", &query), legacy);
                query["kind"] = json!("dimension");
                let explicit = client.request("metadata/creationSchema", &query);
                assert_eq!(explicit["kinds"], json!(["dimension"]));
                query.as_object_mut().unwrap().remove("allKinds");
                assert_eq!(client.request("metadata/creationSchema", &query), explicit);
            } else {
                query["owner"] = json!("catalog:Goods");
                assert_eq!(
                    client.response("metadata/creationSchema", &query)["error"]["data"]["kind"],
                    "creation_unsupported_owner"
                );
                query["owner"] = json!(OWNER);
                query["kind"] = json!("resource");
                assert_eq!(
                    client.response("metadata/creationSchema", &query)["error"]["code"],
                    -32602
                );
            }
        }
        client.finish();
    }
}

#[test]
fn register_field_discovery_shares_type_sets_and_preserves_per_kind_constraints() {
    let stand = named_dimension_fixture();
    let path = stand.0.join("src/InformationRegisters/Codes.xml");
    let before = fs::read(&path).unwrap();
    let mut localized = Vec::new();
    for (locale, writable) in [("en", true), ("ru", true), ("en", false)] {
        let mut client = Client::new(&stand.0, locale);
        let init = client.request("initialize", &json!({"apiVersion":{"major":1,"minor":135},"client":{"name":"register-discovery","version":"1"},"allowPropertyEdits":writable}));
        assert_eq!(init["capabilities"]["registerFieldDiscovery"], true);
        let session = client.request("workspace/open", &json!({"start":{"value":stand.0,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false}));
        let project = &session["projects"][0];
        let args = json!({"sessionId":session["sessionId"],"projectId":project["projectId"],"generation":project["generation"],"owner":OWNER});
        let mut query = args.clone();
        query["allKinds"] = json!(true);
        let aggregate = client.request("metadata/creationSchema", &query);
        assert_eq!(aggregate["owner"], OWNER);
        assert_eq!(aggregate["kindRequired"], true);
        assert_eq!(aggregate["defaultKind"], "resource");
        assert_eq!(aggregate["writable"], writable);
        let options = aggregate["kindOptions"].as_array().unwrap();
        assert_eq!(options.len(), 3);
        let available: Vec<_> = options
            .iter()
            .filter(|option| option["writable"] == true)
            .map(|option| option["value"].clone())
            .collect();
        assert_eq!(aggregate["availableKinds"], json!(available));
        assert_eq!(available.len(), if writable { 3 } else { 0 });
        let sets = aggregate["typeSets"].as_array().unwrap();
        assert!(!sets.is_empty() && sets.len() < options.len());
        for (index, set) in sets.iter().enumerate() {
            assert!(!sets[..index].contains(set));
        }
        let references = aggregate["referencesById"].as_object().unwrap();
        for kind in ["dimension", "resource", "attribute"] {
            let option = options
                .iter()
                .find(|option| option["value"] == kind)
                .unwrap();
            assert_eq!(option["writable"], writable);
            let mut query = args.clone();
            query["kind"] = json!(kind);
            let separate = client.request("metadata/creationSchema", &query);
            for field in ["owner", "snapshot", "xmlContext", "languages"] {
                assert_eq!(aggregate[field], separate[field], "{kind}: {field}");
            }
            assert_eq!(
                option["metadataKind"],
                separate["kindOptions"][0]["metadataKind"]
            );
            assert_eq!(option["caption"], separate["kindOptions"][0]["caption"]);
            let index = usize::try_from(option["typeSet"].as_u64().unwrap()).unwrap();
            let set = &sets[index];
            let mut expected_caps = separate["capabilities"].clone();
            assert_eq!(aggregate["fieldCaptions"], expected_caps["fieldCaptions"]);
            for field in [
                "kinds",
                "kindOptions",
                "ownerKinds",
                "ownerOptions",
                "fieldCaptions",
            ] {
                expected_caps.as_object_mut().unwrap().remove(field);
            }
            assert_eq!(set["capabilities"], expected_caps);
            let resolved: Vec<_> = set["referenceIds"]
                .as_array()
                .unwrap()
                .iter()
                .map(|id| references[id.as_str().unwrap()].clone())
                .collect();
            assert_eq!(json!(resolved), separate["references"]);
            let storage = set["capabilities"]["primitiveTypes"]
                .as_array()
                .unwrap()
                .iter()
                .any(|choice| choice["default"]["kind"] == "valueStorage");
            assert_eq!(storage, kind != "dimension");
        }
        if writable {
            let mut preview = args;
            preview["request"] = json!({"owner":OWNER,"snapshot":aggregate["snapshot"],"kind":"dimension","name":"Stored","types":[{"kind":"valueStorage"}]});
            assert!(client.response("metadata/previewCreate", &preview)["error"].is_object());
            localized.push(aggregate);
        }
        assert_eq!(fs::read(&path).unwrap(), before);
        client.finish();
    }
    assert_eq!(localized[0], localized[1]);
}

fn descriptor(tag: &str, uuid: &str, name: &str, properties: &str, children: &str) -> String {
    format!(
        "<MetaDataObject xmlns='{MD}' xmlns:v8='http://v8.1c.ru/8.1/data/core' xmlns:cfg='http://v8.1c.ru/8.1/data/enterprise/current-config' version='2.20'><{tag} uuid='{uuid}'><Properties><Name>{name}</Name>{properties}</Properties><ChildObjects>{children}</ChildObjects></{tag}></MetaDataObject>"
    )
}

fn named_dimension_fixture() -> support::TestDir {
    let stand = support::TestDir::new();
    let src = stand.0.join("src");
    for dir in ["Catalogs", "DefinedTypes", "InformationRegisters"] {
        fs::create_dir_all(src.join(dir)).unwrap();
    }
    fs::write(
        stand.0.join("eska.toml"),
        "[project]\ntype='configuration'\n",
    )
    .unwrap();
    for (file, tag, uuid, name, props, children) in [
        (
            "Configuration.xml",
            "Configuration",
            "11111111-1111-4111-8111-111111111111",
            "Demo",
            "",
            "<Catalog>Goods</Catalog><DefinedType>SharedReference</DefinedType><InformationRegister>Codes</InformationRegister>",
        ),
        (
            "Catalogs/Goods.xml",
            "Catalog",
            "22222222-2222-4222-8222-222222222222",
            "Goods",
            "",
            "",
        ),
        (
            "DefinedTypes/SharedReference.xml",
            "DefinedType",
            "33333333-3333-4333-8333-333333333333",
            "SharedReference",
            "<Type><v8:Type>cfg:CatalogRef.Goods</v8:Type></Type>",
            "",
        ),
        (
            "InformationRegisters/Codes.xml",
            "InformationRegister",
            "44444444-4444-4444-8444-444444444444",
            "Codes",
            "<InformationRegisterPeriodicity>Nonperiodical</InformationRegisterPeriodicity><WriteMode>Independent</WriteMode>",
            "",
        ),
    ] {
        fs::write(src.join(file), descriptor(tag, uuid, name, props, children)).unwrap();
    }
    stand
}

#[test]
fn defined_dimension_requires_negotiation_and_replays_the_reviewed_plan() {
    let stand = named_dimension_fixture();
    let path = stand.0.join("src/InformationRegisters/Codes.xml");
    let before = fs::read_to_string(&path).unwrap();
    for minor in [130, 131] {
        let mut client = Client::new(&stand.0, "ru");
        let init = client.request("initialize", &json!({"apiVersion":{"major":1,"minor":minor},"client":{"name":"named-dimension","version":"1"},"allowPropertyEdits":true}));
        assert_eq!(
            init["capabilities"]["definedDimensionCreation"].as_bool(),
            (minor == 131).then_some(true)
        );
        let session = client.request("workspace/open", &json!({"start":{"value":stand.0,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false}));
        let project = &session["projects"][0];
        let mut args = json!({"sessionId":session["sessionId"],"projectId":project["projectId"],"generation":project["generation"],"owner":OWNER});
        let legacy = client.request("metadata/creationSchema", &args);
        assert_eq!(legacy["kinds"], json!(["resource"]));
        args["kind"] = json!("dimension");
        let request = json!({"owner":OWNER,"snapshot":legacy["snapshot"],"kind":"dimension","name":"Buyer","types":[{"kind":"reference","object":"defined-type:SharedReference"}]});
        args["request"] = request;
        if minor == 130 {
            args["prepared"] = json!({"request":args["request"].clone()});
            for method in [
                "metadata/creationSchema",
                "metadata/previewCreate",
                "metadata/create",
            ] {
                assert_eq!(client.response(method, &args)["error"]["code"], -32602);
            }
        } else {
            let schema = client.request("metadata/creationSchema", &args);
            assert_eq!(schema["kinds"], json!(["dimension"]));
            assert!(
                schema["references"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|item| item["object"] == "defined-type:SharedReference")
            );
            assert!(
                schema["references"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|item| item["object"] == "catalog:Goods")
            );
            let plan = client.request("metadata/previewCreate", &args);
            assert_eq!(fs::read_to_string(&path).unwrap(), before);
            assert!(plan["prepared"]["definedTypeTargetSnapshot"].is_string());
            args["prepared"] = plan["prepared"].clone();
            let created = client.request("metadata/create", &args);
            assert_eq!(created["objectId"], format!("{OWNER}/dimension:Buyer"));
            assert!(
                fs::read_to_string(&path)
                    .unwrap()
                    .contains("<Name>Buyer</Name>")
            );
        }
        client.finish();
    }
}

#[test]
fn defined_register_attribute_negotiates_minor_and_preserves_old_resource_discovery() {
    let stand = named_dimension_fixture();
    let path = stand.0.join("src/InformationRegisters/Codes.xml");
    let before = fs::read_to_string(&path).unwrap();
    for minor in [131, 132] {
        let mut client = Client::new(&stand.0, "ru");
        let init = client.request("initialize", &json!({"apiVersion":{"major":1,"minor":minor},"client":{"name":"named-register-attribute","version":"1"},"allowPropertyEdits":true}));
        assert_eq!(
            init["capabilities"]["definedRegisterAttributeCreation"].as_bool(),
            (minor == 132).then_some(true)
        );
        let session = client.request("workspace/open", &json!({"start":{"value":stand.0,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false}));
        let project = &session["projects"][0];
        let mut args = json!({"sessionId":session["sessionId"],"projectId":project["projectId"],"generation":project["generation"],"owner":OWNER});
        let legacy = client.request("metadata/creationSchema", &args);
        assert_eq!(legacy["kinds"], json!(["resource"]));
        args["kind"] = json!("attribute");
        args["request"] = json!({"owner":OWNER,"snapshot":legacy["snapshot"],"kind":"attribute","name":"Buyer","types":[{"kind":"reference","object":"defined-type:SharedReference"}]});
        if minor == 131 {
            args["prepared"] = json!({"request":args["request"].clone()});
            for method in [
                "metadata/creationSchema",
                "metadata/previewCreate",
                "metadata/create",
            ] {
                assert_eq!(client.response(method, &args)["error"]["code"], -32602);
            }
            assert_eq!(fs::read_to_string(&path).unwrap(), before);
        } else {
            let schema = client.request("metadata/creationSchema", &args);
            assert_eq!(schema["kinds"], json!(["attribute"]));
            let plan = client.request("metadata/previewCreate", &args);
            assert!(plan["prepared"]["definedTypeTargetSnapshot"].is_string());
            assert_eq!(fs::read_to_string(&path).unwrap(), before);
            args["prepared"] = plan["prepared"].clone();
            let result = client.request("metadata/create", &args);
            assert_eq!(result["objectId"], format!("{OWNER}/attribute:Buyer"));
            assert!(
                fs::read_to_string(&path)
                    .unwrap()
                    .contains("<Indexing>DontIndex</Indexing>")
            );
        }
        client.finish();
    }
}

#[test]
fn direct_resource_discovery_and_preview_without_defined_types() {
    let stand = named_dimension_fixture();
    let config = stand.0.join("src/Configuration.xml");
    fs::write(
        &config,
        fs::read_to_string(&config)
            .unwrap()
            .replace("<DefinedType>SharedReference</DefinedType>", ""),
    )
    .unwrap();
    fs::remove_file(stand.0.join("src/DefinedTypes/SharedReference.xml")).unwrap();
    let path = stand.0.join("src/InformationRegisters/Codes.xml");
    let before = fs::read_to_string(&path).unwrap();
    let mut client = Client::new(&stand.0, "ru");
    client.request("initialize", &json!({"apiVersion":{"major":1,"minor":132},"client":{"name":"direct-resource","version":"1"},"allowPropertyEdits":true}));
    let session = client.request("workspace/open", &json!({"start":{"value":stand.0,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false}));
    let project = &session["projects"][0];
    let mut args = json!({"sessionId":session["sessionId"],"projectId":project["projectId"],"generation":project["generation"],"owner":OWNER});
    let schema = client.request("metadata/creationSchema", &args);
    assert_eq!(schema["kinds"], json!(["resource"]));
    assert_eq!(schema["writable"], true);
    assert_eq!(schema["references"].as_array().unwrap().len(), 1);
    assert_eq!(schema["references"][0]["object"], "catalog:Goods");
    assert_eq!(
        schema["capabilities"]["primitiveTypes"]
            .as_array()
            .unwrap()
            .len(),
        4
    );
    let request = json!({"owner":OWNER,"snapshot":schema["snapshot"],"kind":"resource","name":"Enabled","types":[{"kind":"boolean"}]});
    args["request"] = request.clone();
    args["request"]["types"] = json!([{"kind":"boolean"},{"kind":"string","length":10}]);
    assert!(client.response("metadata/previewCreate", &args)["error"].is_object());
    assert_eq!(fs::read_to_string(&path).unwrap(), before);
    args["request"] = request;
    let plan = client.request("metadata/previewCreate", &args);
    assert_eq!(fs::read_to_string(&path).unwrap(), before);
    args["prepared"] = plan["prepared"].clone();
    let result = client.request("metadata/create", &args);
    assert_eq!(result["objectId"], format!("{OWNER}/resource:Enabled"));
    let after = fs::read_to_string(&path).unwrap();
    assert!(after.contains("<v8:Type>xs:boolean</v8:Type>"));
    assert!(after.contains("<Indexing>DontIndex</Indexing>"));
    client.finish();
}

#[test]
fn direct_dimension_primitive_schema_rejects_unbounded_and_composite_keys() {
    let stand = named_dimension_fixture();
    let path = stand.0.join("src/InformationRegisters/Codes.xml");
    let before = fs::read_to_string(&path).unwrap();
    let mut client = Client::new(&stand.0, "ru");
    client.request("initialize", &json!({"apiVersion":{"major":1,"minor":132},"client":{"name":"direct-dimension","version":"1"},"allowPropertyEdits":true}));
    let session = client.request("workspace/open", &json!({"start":{"value":stand.0,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false}));
    let project = &session["projects"][0];
    let mut args = json!({"sessionId":session["sessionId"],"projectId":project["projectId"],"generation":project["generation"],"owner":OWNER,"kind":"dimension"});
    let schema = client.request("metadata/creationSchema", &args);
    assert_eq!(schema["capabilities"]["limits"]["stringLengthMin"], 1);
    assert_eq!(schema["capabilities"]["limits"]["stringLengthMax"], 255);
    let request = json!({"owner":OWNER,"snapshot":schema["snapshot"],"kind":"dimension","name":"Enabled","types":[{"kind":"boolean"}]});
    for types in [
        json!([{"kind":"string","length":0,"fixed":false}]),
        json!([{"kind":"string","length":256,"fixed":false}]),
        json!([{"kind":"boolean"},{"kind":"number","digits":10,"fractionDigits":0,"nonNegative":false}]),
    ] {
        args["request"] = request.clone();
        args["request"]["types"] = types;
        assert!(client.response("metadata/previewCreate", &args)["error"].is_object());
        assert_eq!(fs::read_to_string(&path).unwrap(), before);
    }
    args["request"] = request;
    let plan = client.request("metadata/previewCreate", &args);
    assert_eq!(fs::read_to_string(&path).unwrap(), before);
    args["prepared"] = plan["prepared"].clone();
    let result = client.request("metadata/create", &args);
    assert_eq!(result["objectId"], format!("{OWNER}/dimension:Enabled"));
    assert!(
        fs::read_to_string(&path)
            .unwrap()
            .contains("<v8:Type>xs:boolean</v8:Type>")
    );
    client.finish();
}

#[test]
fn direct_register_attribute_accepts_one_scalar_and_keeps_named_types() {
    let stand = named_dimension_fixture();
    let path = stand.0.join("src/InformationRegisters/Codes.xml");
    let before = fs::read_to_string(&path).unwrap();
    let mut client = Client::new(&stand.0, "ru");
    client.request("initialize", &json!({"apiVersion":{"major":1,"minor":132},"client":{"name":"direct-attribute","version":"1"},"allowPropertyEdits":true}));
    let session = client.request("workspace/open", &json!({"start":{"value":stand.0,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false}));
    let project = &session["projects"][0];
    let mut args = json!({"sessionId":session["sessionId"],"projectId":project["projectId"],"generation":project["generation"],"owner":OWNER,"kind":"attribute"});
    let schema = client.request("metadata/creationSchema", &args);
    assert_eq!(schema["capabilities"]["limits"]["stringLengthMin"], 0);
    assert!(
        schema["references"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["object"] == "defined-type:SharedReference")
    );
    assert!(
        schema["references"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["object"] == "catalog:Goods")
    );
    assert_eq!(
        schema["capabilities"]["primitiveTypes"]
            .as_array()
            .unwrap()
            .len(),
        4
    );
    let request = json!({"owner":OWNER,"snapshot":schema["snapshot"],"kind":"attribute","name":"Enabled","types":[{"kind":"boolean"}]});
    args["request"] = request.clone();
    args["request"]["types"] =
        json!([{"kind":"boolean"},{"kind":"string","length":0,"fixed":false}]);
    assert!(client.response("metadata/previewCreate", &args)["error"].is_object());
    assert_eq!(fs::read_to_string(&path).unwrap(), before);
    args["request"] = request;
    let plan = client.request("metadata/previewCreate", &args);
    assert_eq!(fs::read_to_string(&path).unwrap(), before);
    args["prepared"] = plan["prepared"].clone();
    let result = client.request("metadata/create", &args);
    assert_eq!(result["objectId"], format!("{OWNER}/attribute:Enabled"));
    assert!(
        fs::read_to_string(&path)
            .unwrap()
            .contains("<v8:Type>xs:boolean</v8:Type>")
    );
    client.finish();
}

#[test]
fn direct_register_attribute_snapshots_reference_target() {
    let stand = named_dimension_fixture();
    let path = stand.0.join("src/InformationRegisters/Codes.xml");
    let target = stand.0.join("src/Catalogs/Goods.xml");
    let before = fs::read_to_string(&path).unwrap();
    let original = fs::read_to_string(&target).unwrap();
    let mut client = Client::new(&stand.0, "ru");
    client.request("initialize", &json!({"apiVersion":{"major":1,"minor":132},"client":{"name":"direct-attribute-reference","version":"1"},"allowPropertyEdits":true}));
    let session = client.request("workspace/open", &json!({"start":{"value":stand.0,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false}));
    let project = &session["projects"][0];
    let mut args = json!({"sessionId":session["sessionId"],"projectId":project["projectId"],"generation":project["generation"],"owner":OWNER,"kind":"attribute"});
    let schema = client.request("metadata/creationSchema", &args);
    args["request"] = json!({"owner":OWNER,"snapshot":schema["snapshot"],"kind":"attribute","name":"Buyer","types":[{"kind":"reference","object":"catalog:Goods"}]});
    let plan = client.request("metadata/previewCreate", &args);
    assert_eq!(fs::read_to_string(&path).unwrap(), before);
    assert!(plan["prepared"]["referenceSnapshots"]["catalog:Goods"].is_string());
    args["prepared"] = plan["prepared"].clone();
    fs::write(&target, original.replace("2.20", "2.22")).unwrap();
    assert!(client.response("metadata/create", &args)["error"].is_object());
    assert_eq!(fs::read_to_string(&path).unwrap(), before);
    fs::write(&target, original).unwrap();
    let result = client.request("metadata/create", &args);
    assert_eq!(result["objectId"], format!("{OWNER}/attribute:Buyer"));
    let after = fs::read_to_string(&path).unwrap();
    assert!(
        after.contains("<v8:Type>cfg:CatalogRef.Goods</v8:Type>") && !after.contains("TypeSet")
    );
    client.finish();
}

#[test]
fn direct_dimension_composite_discovery_and_exact_preview() {
    direct_field_composite_discovery_and_exact_preview("dimension");
}

#[test]
fn direct_resource_composite_discovery_and_exact_preview() {
    direct_field_composite_discovery_and_exact_preview("resource");
}

#[test]
fn direct_attribute_composite_discovery_and_exact_preview() {
    direct_field_composite_discovery_and_exact_preview("attribute");
}

fn direct_field_composite_discovery_and_exact_preview(kind: &str) {
    let stand = named_dimension_fixture();
    let path = stand.0.join("src/InformationRegisters/Codes.xml");
    let before = fs::read_to_string(&path).unwrap();
    let config = stand.0.join("src/Configuration.xml");
    fs::write(
        &config,
        fs::read_to_string(&config).unwrap().replace(
            "<Catalog>Goods</Catalog>",
            "<Catalog>Goods</Catalog><Catalog>Other</Catalog>",
        ),
    )
    .unwrap();
    let target = stand.0.join("src/Catalogs/Other.xml");
    let original = descriptor(
        "Catalog",
        "55555555-5555-4555-8555-555555555555",
        "Other",
        "",
        "",
    );
    fs::write(&target, &original).unwrap();
    let mut client = Client::new(&stand.0, "ru");
    client.request("initialize",&json!({"apiVersion":{"major":1,"minor":132},"client":{"name":"composite-dimension","version":"1"},"allowPropertyEdits":true}));
    let session=client.request("workspace/open",&json!({"start":{"value":stand.0,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false}));
    let project = &session["projects"][0];
    let mut args = json!({"sessionId":session["sessionId"],"projectId":project["projectId"],"generation":project["generation"],"owner":OWNER,"kind":kind});
    let schema = client.request("metadata/creationSchema", &args);
    assert!(
        schema["capabilities"]["sameFamilyReferenceCombinations"]
            .as_array()
            .unwrap()
            .iter()
            .any(|group| group["kind"] == "Catalog"
                && group["maxMembers"] == 4
                && group["caption"]["ru-RU"].is_string())
    );
    let request = json!({"owner":OWNER,"snapshot":schema["snapshot"],"kind":kind,"name":"Composite","types":[{"kind":"reference","object":"catalog:Goods"},{"kind":"reference","object":"catalog:Other"}]});
    args["request"] = request;
    let plan = client.request("metadata/previewCreate", &args);
    assert_eq!(
        plan["prepared"]["referenceSnapshots"]
            .as_object()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), before);
    args["prepared"] = plan["prepared"].clone();
    fs::write(&target, original.replace("2.20", "2.22")).unwrap();
    assert!(client.response("metadata/create", &args)["error"].is_object());
    assert_eq!(fs::read_to_string(&path).unwrap(), before);
    fs::write(&target, original).unwrap();
    let result = client.request("metadata/create", &args);
    assert_eq!(result["objectId"], format!("{OWNER}/{kind}:Composite"));
    let after = fs::read_to_string(&path).unwrap();
    assert!(
        after.contains("cfg:CatalogRef.Goods")
            && after.contains("cfg:CatalogRef.Other")
            && !after.contains("TypeSet")
    );
    client.finish();
}

#[test]
fn special_register_types_are_negotiated_and_previewed_without_write() {
    let stand = named_dimension_fixture();
    let path = stand.0.join("src/InformationRegisters/Codes.xml");
    let before = fs::read_to_string(&path).unwrap();
    for minor in [132, 133] {
        let mut client = Client::new(&stand.0, "ru");
        client.request("initialize", &json!({"apiVersion":{"major":1,"minor":minor},"client":{"name":"special-register","version":"1"},"allowPropertyEdits":true}));
        let session = client.request("workspace/open", &json!({"start":{"value":stand.0,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false}));
        let project = &session["projects"][0];
        let mut args = json!({"sessionId":session["sessionId"],"projectId":project["projectId"],"generation":project["generation"],"owner":OWNER,"kind":"resource"});
        let schema = client.request("metadata/creationSchema", &args);
        let choices = schema["capabilities"]["primitiveTypes"].as_array().unwrap();
        for kind in ["uuid", "valueStorage"] {
            assert_eq!(
                choices
                    .iter()
                    .any(|choice| choice["default"]["kind"] == kind),
                minor == 133
            );
            args["request"] = json!({"owner":OWNER,"snapshot":schema["snapshot"],"kind":"resource","name":"Special","types":[{"kind":kind}]});
            if minor == 132 {
                args["prepared"] = json!({"request":args["request"].clone()});
                for method in ["metadata/previewCreate", "metadata/create"] {
                    assert_eq!(client.response(method, &args)["error"]["code"], -32602);
                }
            } else {
                let plan = client.request("metadata/previewCreate", &args);
                assert_eq!(plan["prepared"]["request"]["types"], json!([{"kind":kind}]));
            }
            assert_eq!(fs::read_to_string(&path).unwrap(), before);
        }
        let catalog = stand.0.join("src/Catalogs/Goods.xml");
        let unchanged = fs::read_to_string(&catalog).unwrap();
        args["owner"] = json!("catalog:Goods");
        args["kind"] = json!("attribute");
        let schema = client.request("metadata/creationSchema", &args);
        for kind in ["uuid", "valueStorage"] {
            let choices = schema["capabilities"]["primitiveTypes"].as_array().unwrap();
            assert_eq!(choices.iter().any(|choice| choice["default"]["kind"] == kind && choice["singleOnly"] == true), minor == 133);
            args["request"] = json!({"owner":"catalog:Goods","snapshot":schema["snapshot"],"kind":"attribute","name":"Special","types":[{"kind":kind}]});
            if minor == 132 {
                assert_eq!(
                    client.response("metadata/previewCreate", &args)["error"]["code"],
                    -32602
                );
            } else {
                let plan = client.request("metadata/previewCreate", &args);
                assert_eq!(plan["prepared"]["request"]["types"], json!([{"kind":kind}]));
            }
            assert_eq!(fs::read_to_string(&catalog).unwrap(), unchanged);
        }
        client.finish();
    }
}

#[test]
fn recorder_numbers_keep_named_reference_and_discover_date() {
    let stand = named_dimension_fixture();
    let path = stand.0.join("src/InformationRegisters/Codes.xml");
    let before = fs::read_to_string(&path).unwrap().replace("Nonperiodical","Second").replace("Independent","RecorderSubordinate").replace("</WriteMode>","</WriteMode><MainFilterOnPeriod>false</MainFilterOnPeriod><EnableTotalsSliceFirst>false</EnableTotalsSliceFirst><EnableTotalsSliceLast>false</EnableTotalsSliceLast>");
    fs::write(&path, &before).unwrap();
    let mut client = Client::new(&stand.0, "ru");
    client.request("initialize",&json!({"apiVersion":{"major":1,"minor":132},"client":{"name":"recorder-number","version":"1"},"allowPropertyEdits":true}));
    let session=client.request("workspace/open",&json!({"start":{"value":stand.0,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false}));
    let project = &session["projects"][0];
    let mut args = json!({"sessionId":session["sessionId"],"projectId":project["projectId"],"generation":project["generation"],"owner":OWNER,"kind":"resource"});
    let schema = client.request("metadata/creationSchema", &args);
    let choices = schema["capabilities"]["primitiveTypes"].as_array().unwrap();
    assert_eq!(choices.len(), 4);
    assert!(
        choices
            .iter()
            .any(|choice| choice["default"]["kind"] == "number")
    );
    assert!(
        choices
            .iter()
            .any(|choice| choice["default"]["kind"] == "date")
    );
    assert!(
        schema["references"]
            .as_array()
            .unwrap()
            .iter()
            .any(|choice| choice["object"] == "defined-type:SharedReference")
    );
    let request = json!({"owner":OWNER,"snapshot":schema["snapshot"],"kind":"resource","name":"Numeric","types":[{"kind":"number","digits":15,"fractionDigits":2,"nonNegative":true}]});
    args["request"] = request.clone();
    args["request"]["types"] = json!([{"kind":"string","length":10,"fixed":true}]);
    assert!(client.response("metadata/previewCreate", &args)["error"].is_object());
    args["request"] = request;
    let plan = client.request("metadata/previewCreate", &args);
    assert_eq!(fs::read_to_string(&path).unwrap(), before);
    args["prepared"] = plan["prepared"].clone();
    client.request("metadata/create", &args);
    assert!(
        fs::read_to_string(&path)
            .unwrap()
            .contains("<v8:Type>xs:decimal</v8:Type>")
    );
    client.finish();
}

#[test]
fn recorder_dates_discover_all_fractions_and_apply_exact_preview() {
    let stand = named_dimension_fixture();
    let path = stand.0.join("src/InformationRegisters/Codes.xml");
    let before = fs::read_to_string(&path).unwrap().replace("Nonperiodical","Second").replace("Independent","RecorderSubordinate").replace("</WriteMode>","</WriteMode><MainFilterOnPeriod>false</MainFilterOnPeriod><EnableTotalsSliceFirst>false</EnableTotalsSliceFirst><EnableTotalsSliceLast>false</EnableTotalsSliceLast>");
    fs::write(&path, &before).unwrap();
    let mut client = Client::new(&stand.0, "ru");
    client.request("initialize",&json!({"apiVersion":{"major":1,"minor":132},"client":{"name":"recorder-date","version":"1"},"allowPropertyEdits":true}));
    let session=client.request("workspace/open",&json!({"start":{"value":stand.0,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false}));
    let project = &session["projects"][0];
    let mut args = json!({"sessionId":session["sessionId"],"projectId":project["projectId"],"generation":project["generation"],"owner":OWNER,"kind":"resource"});
    let schema = client.request("metadata/creationSchema", &args);
    assert_eq!(
        schema["capabilities"]["dateFractions"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
    let choices = schema["capabilities"]["primitiveTypes"].as_array().unwrap();
    assert_eq!(choices.len(), 4);
    assert!(
        choices
            .iter()
            .any(|choice| choice["default"]["kind"] == "number")
    );
    assert!(
        choices
            .iter()
            .any(|choice| choice["default"]["kind"] == "date")
    );
    assert!(
        schema["references"]
            .as_array()
            .unwrap()
            .iter()
            .any(|choice| choice["object"] == "defined-type:SharedReference")
    );
    let request = json!({"owner":OWNER,"snapshot":schema["snapshot"],"kind":"resource","name":"Appointment","types":[{"kind":"date","fractions":"time"}]});
    args["request"] = request.clone();
    args["request"]["types"] = json!([{"kind":"string","length":10,"fixed":true}]);
    assert!(client.response("metadata/previewCreate", &args)["error"].is_object());
    args["request"] = request;
    let plan = client.request("metadata/previewCreate", &args);
    assert_eq!(fs::read_to_string(&path).unwrap(), before);
    args["prepared"] = plan["prepared"].clone();
    client.request("metadata/create", &args);
    assert!(
        fs::read_to_string(&path)
            .unwrap()
            .contains("<v8:DateFractions>Time</v8:DateFractions>")
    );
    client.finish();
}

#[test]
fn recorder_catalog_dimension_schema_preview_apply_and_other_families() {
    let stand = named_dimension_fixture();
    let path = stand.0.join("src/InformationRegisters/Codes.xml");
    let before = fs::read_to_string(&path).unwrap().replace("Nonperiodical","Second").replace("Independent","RecorderSubordinate").replace("</WriteMode>","</WriteMode><MainFilterOnPeriod>false</MainFilterOnPeriod><EnableTotalsSliceFirst>false</EnableTotalsSliceFirst><EnableTotalsSliceLast>false</EnableTotalsSliceLast>");
    fs::write(&path, &before).unwrap();
    let mut client = Client::new(&stand.0, "ru");
    client.request("initialize",&json!({"apiVersion":{"major":1,"minor":133},"client":{"name":"recorder-catalog-dimension","version":"1"},"allowPropertyEdits":true}));
    let session=client.request("workspace/open",&json!({"start":{"value":stand.0,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false}));
    let project = &session["projects"][0];
    let mut args = json!({"sessionId":session["sessionId"],"projectId":project["projectId"],"generation":project["generation"],"owner":OWNER,"kind":"dimension"});
    let schema = client.request("metadata/creationSchema", &args);
    assert_eq!(
        schema["capabilities"]["primitiveTypes"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
    let refs = schema["references"].as_array().unwrap();
    assert!(
        refs.iter()
            .any(|choice| choice["object"] == "catalog:Goods")
    );
    assert!(refs.iter().all(|choice| {
        let id = choice["object"].as_str().unwrap();
        id.starts_with("catalog:") || id.starts_with("document:")
    }));
    let request = json!({"owner":OWNER,"snapshot":schema["snapshot"],"kind":"dimension","name":"DirectCatalog","types":[{"kind":"reference","object":"catalog:Goods"}]});
    args["request"] = request.clone();
    args["request"]["types"] =
        json!([{"kind":"reference","object":"defined-type:SharedReference"}]);
    assert!(client.response("metadata/previewCreate", &args)["error"].is_object());
    args["request"] = request;
    let plan = client.request("metadata/previewCreate", &args);
    assert_eq!(fs::read_to_string(&path).unwrap(), before);
    args["prepared"] = plan["prepared"].clone();
    client.request("metadata/create", &args);
    let after = fs::read_to_string(&path).unwrap();
    assert!(
        after.contains("<v8:Type>cfg:CatalogRef.Goods</v8:Type>") && !after.contains("TypeSet")
    );
    client.finish();
}

#[test]
fn independent_periodic_catalog_dimension_keeps_named_choices() {
    let stand = named_dimension_fixture();
    let path = stand.0.join("src/InformationRegisters/Codes.xml");
    let before = fs::read_to_string(&path).unwrap().replace("Nonperiodical","Day").replace("</WriteMode>","</WriteMode><MainFilterOnPeriod>false</MainFilterOnPeriod><EnableTotalsSliceFirst>false</EnableTotalsSliceFirst><EnableTotalsSliceLast>false</EnableTotalsSliceLast>");
    fs::write(&path, &before).unwrap();
    let mut client = Client::new(&stand.0, "ru");
    client.request("initialize",&json!({"apiVersion":{"major":1,"minor":133},"client":{"name":"independent-periodic-catalog-dimension","version":"1"},"allowPropertyEdits":true}));
    let session=client.request("workspace/open",&json!({"start":{"value":stand.0,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false}));
    let project = &session["projects"][0];
    let mut args = json!({"sessionId":session["sessionId"],"projectId":project["projectId"],"generation":project["generation"],"owner":OWNER,"kind":"dimension"});
    let schema = client.request("metadata/creationSchema", &args);
    assert_eq!(
        schema["capabilities"]["primitiveTypes"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
    let refs = schema["references"].as_array().unwrap();
    assert!(
        refs.iter()
            .any(|choice| choice["object"] == "catalog:Goods")
    );
    assert!(
        refs.iter()
            .any(|choice| choice["object"] == "defined-type:SharedReference")
    );
    assert!(
        refs.iter()
            .all(|choice| choice["object"] == "defined-type:SharedReference"
                || choice["object"].as_str().unwrap().starts_with("catalog:")
                || choice["object"].as_str().unwrap().starts_with("document:"))
    );
    let request = json!({"owner":OWNER,"snapshot":schema["snapshot"],"kind":"dimension","name":"DirectCatalog","types":[{"kind":"reference","object":"catalog:Goods"}]});
    args["request"] = request.clone();
    args["request"]["types"] = json!([{"kind":"reference","object":"document:Sale"}]);
    // A document absent from the registry must still be refused.
    assert!(client.response("metadata/previewCreate", &args)["error"].is_object());
    args["request"] = request;
    let plan = client.request("metadata/previewCreate", &args);
    assert_eq!(fs::read_to_string(&path).unwrap(), before);
    args["prepared"] = plan["prepared"].clone();
    client.request("metadata/create", &args);
    let after = fs::read_to_string(&path).unwrap();
    assert!(
        after.contains("<v8:Type>cfg:CatalogRef.Goods</v8:Type>") && !after.contains("TypeSet")
    );
    client.finish();
}

#[test]
fn independent_periodic_boolean_resources_keep_verified_named_choices() {
    let stand = named_dimension_fixture();
    let path = stand.0.join("src/InformationRegisters/Codes.xml");
    let before = fs::read_to_string(&path).unwrap().replace("Nonperiodical","Second").replace("</WriteMode>","</WriteMode><MainFilterOnPeriod>false</MainFilterOnPeriod><EnableTotalsSliceFirst>false</EnableTotalsSliceFirst><EnableTotalsSliceLast>false</EnableTotalsSliceLast>");
    fs::write(&path, &before).unwrap();
    let mut client = Client::new(&stand.0, "ru");
    client.request("initialize",&json!({"apiVersion":{"major":1,"minor":133},"client":{"name":"periodic-boolean-resource","version":"1"},"allowPropertyEdits":true}));
    let session=client.request("workspace/open",&json!({"start":{"value":stand.0,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false}));
    let project = &session["projects"][0];
    let mut args = json!({"sessionId":session["sessionId"],"projectId":project["projectId"],"generation":project["generation"],"owner":OWNER,"kind":"resource"});
    let schema = client.request("metadata/creationSchema", &args);
    let choices = schema["capabilities"]["primitiveTypes"].as_array().unwrap();
    assert_eq!(choices.len(), 4);
    for kind in ["boolean", "number"] {
        assert!(
            choices
                .iter()
                .any(|choice| choice["default"]["kind"] == kind)
        );
    }
    let refs = schema["references"].as_array().unwrap();
    assert_eq!(refs.len(), 2);
    for object in ["defined-type:SharedReference", "catalog:Goods"] {
        assert!(refs.iter().any(|reference| reference["object"] == object));
    }
    let request = json!({"owner":OWNER,"snapshot":schema["snapshot"],"kind":"resource","name":"Flag","types":[{"kind":"boolean"}]});
    args["request"] = request.clone();
    args["request"]["types"] =
        json!([{"kind":"number","digits":39,"fractionDigits":0,"nonNegative":false}]);
    assert!(client.response("metadata/previewCreate", &args)["error"].is_object());
    args["request"] = request;
    let plan = client.request("metadata/previewCreate", &args);
    assert_eq!(fs::read_to_string(&path).unwrap(), before);
    args["prepared"] = plan["prepared"].clone();
    let applied = client.request("metadata/create", &args);
    args["generation"] = applied["generation"].clone();
    let after = fs::read_to_string(&path).unwrap();
    assert!(after.contains("<v8:Type>xs:boolean</v8:Type>") && !after.contains("TypeSet"));
    let schema = client.request("metadata/creationSchema", &args);
    args["request"] = json!({"owner":OWNER,"snapshot":schema["snapshot"],"kind":"resource","name":"Buyer","types":[{"kind":"reference","object":"catalog:Goods"}]});
    let plan = client.request("metadata/previewCreate", &args);
    let target = stand.0.join("src/Catalogs/Goods.xml");
    let original_target = fs::read_to_string(&target).unwrap();
    fs::write(&target, format!("{original_target}<!-- stale -->")).unwrap();
    args["prepared"] = plan["prepared"].clone();
    assert!(client.response("metadata/create", &args)["error"].is_object());
    assert_eq!(fs::read_to_string(&path).unwrap(), after);
    fs::write(&target, original_target).unwrap();
    let applied = client.request("metadata/create", &args);
    args["generation"] = applied["generation"].clone();
    assert!(
        fs::read_to_string(&path)
            .unwrap()
            .contains("<v8:Type>cfg:CatalogRef.Goods</v8:Type>")
    );
    let schema = client.request("metadata/creationSchema", &args);
    let before_number = fs::read_to_string(&path).unwrap();
    args["request"] = json!({"owner":OWNER,"snapshot":schema["snapshot"],"kind":"resource","name":"Amount","types":[{"kind":"number","digits":5,"fractionDigits":2,"nonNegative":true}]});
    let plan = client.request("metadata/previewCreate", &args);
    assert_eq!(fs::read_to_string(&path).unwrap(), before_number);
    args["prepared"] = plan["prepared"].clone();
    client.request("metadata/create", &args);
    let final_xml = fs::read_to_string(&path).unwrap();
    for part in [
        "<v8:Type>xs:decimal</v8:Type>",
        "<v8:Digits>5</v8:Digits>",
        "<v8:FractionDigits>2</v8:FractionDigits>",
        "<v8:AllowedSign>Nonnegative</v8:AllowedSign>",
        "<v8:Type>xs:boolean</v8:Type>",
        "<v8:Type>cfg:CatalogRef.Goods</v8:Type>",
    ] {
        assert!(final_xml.contains(part));
    }
    client.finish();
}

#[test]
fn independent_periodic_catalog_resources_reject_mixed_root_without_regressing_named_choices() {
    let stand = named_dimension_fixture();
    let path = stand.0.join("src/InformationRegisters/Codes.xml");
    let before = fs::read_to_string(&path).unwrap().replace("Nonperiodical", "Second").replace("</WriteMode>","</WriteMode><MainFilterOnPeriod>false</MainFilterOnPeriod><EnableTotalsSliceFirst>false</EnableTotalsSliceFirst><EnableTotalsSliceLast>false</EnableTotalsSliceLast>");
    fs::write(&path, &before).unwrap();
    let configuration = stand.0.join("src/Configuration.xml");
    let xml = fs::read_to_string(&configuration).unwrap();
    fs::write(&configuration, xml.replace("2.20", "2.22")).unwrap();
    let mut client = Client::new(&stand.0, "en");
    client.request("initialize", &json!({"apiVersion":{"major":1,"minor":133},"client":{"name":"periodic-catalog-mixed-root","version":"1"},"allowPropertyEdits":true}));
    let session = client.request("workspace/open", &json!({"start":{"value":stand.0,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false}));
    let project = &session["projects"][0];
    let mut args = json!({"sessionId":session["sessionId"],"projectId":project["projectId"],"generation":project["generation"],"owner":OWNER,"kind":"resource"});
    let schema = client.request("metadata/creationSchema", &args);
    let refs = schema["references"].as_array().unwrap();
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0]["object"], "defined-type:SharedReference");
    assert_eq!(schema["capabilities"]["primitiveTypes"], json!([]));
    args["request"] = json!({"owner":OWNER,"snapshot":schema["snapshot"],"kind":"resource","name":"Buyer","types":[{"kind":"reference","object":"catalog:Goods"}]});
    assert!(client.response("metadata/previewCreate", &args)["error"].is_object());
    args["request"]["types"] =
        json!([{"kind":"number","digits":5,"fractionDigits":2,"nonNegative":true}]);
    assert!(client.response("metadata/previewCreate", &args)["error"].is_object());
    assert_eq!(fs::read_to_string(&path).unwrap(), before);
    client.finish();
}

#[test]
fn recorder_catalog_resources_keep_named_choices_and_reject_mixed_roots() {
    for period in ["Day", "Second"] {
        for mixed in [false, true] {
            let stand = named_dimension_fixture();
            let path = stand.0.join("src/InformationRegisters/Codes.xml");
            let before=fs::read_to_string(&path).unwrap().replace("Nonperiodical",period).replace("Independent","RecorderSubordinate").replace("</WriteMode>","</WriteMode><MainFilterOnPeriod>false</MainFilterOnPeriod><EnableTotalsSliceFirst>false</EnableTotalsSliceFirst><EnableTotalsSliceLast>false</EnableTotalsSliceLast>");
            fs::write(&path, &before).unwrap();
            let config = stand.0.join("src/Configuration.xml");
            let mut descriptor_xml = fs::read_to_string(&config).unwrap().replace(
                "<Catalog>Goods</Catalog>",
                "<Catalog>Goods</Catalog><Catalog>Other</Catalog>",
            );
            if mixed {
                descriptor_xml = descriptor_xml.replace("2.20", "2.22");
            }
            fs::write(&config, descriptor_xml).unwrap();
            fs::write(
                stand.0.join("src/Catalogs/Other.xml"),
                descriptor(
                    "Catalog",
                    "55555555-5555-4555-8555-555555555555",
                    "Other",
                    "",
                    "",
                ),
            )
            .unwrap();
            let mut client = Client::new(&stand.0, "en");
            client.request("initialize",&json!({"apiVersion":{"major":1,"minor":133},"client":{"name":"recorder-catalog","version":"1"},"allowPropertyEdits":true}));
            let session=client.request("workspace/open",&json!({"start":{"value":stand.0,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false}));
            let project = &session["projects"][0];
            let mut args = json!({"sessionId":session["sessionId"],"projectId":project["projectId"],"generation":project["generation"],"owner":OWNER,"kind":"resource"});
            let schema = client.request("metadata/creationSchema", &args);
            let refs = schema["references"].as_array().unwrap();
            assert_eq!(refs.iter().any(|c| c["object"] == "catalog:Goods"), !mixed);
            if period == "Second" {
                assert!(
                    refs.iter()
                        .any(|c| c["object"] == "defined-type:SharedReference")
                );
            }
            assert_eq!(
                schema["capabilities"]["primitiveTypes"]
                    .as_array()
                    .unwrap()
                    .len(),
                if mixed { 0 } else { 4 }
            );
            args["request"] = json!({"owner":OWNER,"snapshot":schema["snapshot"],"kind":"resource","name":"Buyer","types":[{"kind":"reference","object":"catalog:Goods"}]});
            if mixed {
                assert!(client.response("metadata/previewCreate", &args)["error"].is_object());
                assert_eq!(fs::read_to_string(&path).unwrap(), before);
            } else {
                let original_types = args["request"]["types"].clone();
                args["request"]["types"] = json!([{"kind":"reference","object":"catalog:Goods"},{"kind":"reference","object":"catalog:Other"}]);
                assert!(client.response("metadata/previewCreate", &args)["error"].is_object());
                assert_eq!(fs::read_to_string(&path).unwrap(), before);
                args["request"]["types"] = original_types;
                let plan = client.request("metadata/previewCreate", &args);
                assert_eq!(fs::read_to_string(&path).unwrap(), before);
                let target = stand.0.join("src/Catalogs/Goods.xml");
                let original = fs::read_to_string(&target).unwrap();
                fs::write(&target, format!("{original}<!-- stale -->")).unwrap();
                args["prepared"] = plan["prepared"].clone();
                assert!(client.response("metadata/create", &args)["error"].is_object());
                assert_eq!(fs::read_to_string(&path).unwrap(), before);
                fs::write(&target, &original).unwrap();
                client.request("metadata/create", &args);
                assert!(
                    fs::read_to_string(&path)
                        .unwrap()
                        .contains("<v8:Type>cfg:CatalogRef.Goods</v8:Type>")
                );
            }
            client.finish();
        }
    }
}

#[test]
fn independent_periodic_enum_resources_are_scoped_and_preserve_existing_choices() {
    for (kind, mixed, allowed) in [
        ("resource", false, true),
        ("resource", true, false),
        ("dimension", false, true),
    ] {
        check_periodic_enum_resources("Second", "Independent", kind, mixed, allowed);
    }
}

fn check_periodic_enum_resources(
    period: &str,
    write_mode: &str,
    kind: &str,
    mixed: bool,
    allowed: bool,
) {
    let stand = named_dimension_fixture();
    let path = stand.0.join("src/InformationRegisters/Codes.xml");
    let before=fs::read_to_string(&path).unwrap().replace("Nonperiodical",period).replace("Independent",write_mode).replace("</WriteMode>","</WriteMode><MainFilterOnPeriod>false</MainFilterOnPeriod><EnableTotalsSliceFirst>false</EnableTotalsSliceFirst><EnableTotalsSliceLast>false</EnableTotalsSliceLast>");
    fs::write(&path, &before).unwrap();
    let config = stand.0.join("src/Configuration.xml");
    let mut xml = fs::read_to_string(&config).unwrap().replace(
        "<Catalog>Goods</Catalog>",
        "<Catalog>Goods</Catalog><Enum>Status</Enum><Enum>Other</Enum>",
    );
    if mixed {
        xml = xml.replace("2.20", "2.22");
    }
    fs::write(&config, xml).unwrap();
    fs::create_dir_all(stand.0.join("src/Enums")).unwrap();
    for (name, uuid) in [
        ("Status", "55555555-5555-4555-8555-555555555555"),
        ("Other", "66666666-6666-4666-8666-666666666666"),
    ] {
        let mut source = descriptor("Enum", uuid, name, "", "");
        if kind == "dimension" && allowed {
            let prefix = if name == "Status" {
                "11111111"
            } else {
                "22222222"
            };
            let generated = format!(
                "<InternalInfo><xr:GeneratedType name='EnumRef.{name}' category='Ref'><xr:TypeId>{prefix}-1111-4111-8111-000000000012</xr:TypeId><xr:ValueId>{prefix}-1111-4111-8111-000000000013</xr:ValueId></xr:GeneratedType></InternalInfo><Properties>"
            );
            let values = format!(
                "<ChildObjects><EnumValue uuid='{prefix}-1111-4111-8111-000000000010'><Properties><Name>First</Name></Properties></EnumValue><EnumValue uuid='{prefix}-1111-4111-8111-000000000011'><Properties><Name>Second</Name></Properties></EnumValue></ChildObjects>"
            );
            source = source.replace("version='2.20'", "xmlns:xs='http://www.w3.org/2001/XMLSchema' xmlns:xsi='http://www.w3.org/2001/XMLSchema-instance' xmlns:xr='http://v8.1c.ru/8.3/xcf/readable' version='2.20'")
                .replacen("<Properties>", &generated, 1)
                .replace("<ChildObjects></ChildObjects>", &values);
        }
        fs::write(stand.0.join(format!("src/Enums/{name}.xml")), source).unwrap();
    }
    let mut client = Client::new(&stand.0, "en");
    client.request("initialize",&json!({"apiVersion":{"major":1,"minor":133},"client":{"name":"register-enum","version":"1"},"allowPropertyEdits":true}));
    let session=client.request("workspace/open",&json!({"start":{"value":stand.0,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false}));
    let project = &session["projects"][0];
    let mut args = json!({"sessionId":session["sessionId"],"projectId":project["projectId"],"generation":project["generation"],"owner":OWNER,"kind":kind});
    let schema = client.request("metadata/creationSchema", &args);
    let refs = schema["references"].as_array().unwrap();
    assert_eq!(refs.iter().any(|r| r["object"] == "enum:Status"), allowed);
    assert_eq!(refs.iter().any(|r| r["object"] == "catalog:Goods"), !mixed);
    if kind == "resource" && period == "Second" {
        assert!(
            refs.iter()
                .any(|r| r["object"] == "defined-type:SharedReference")
        );
    }
    if allowed {
        assert_eq!(
            schema["capabilities"]["primitiveTypes"]
                .as_array()
                .unwrap()
                .len(),
            if kind == "dimension" {
                if write_mode == "Independent" && period == "Second" {
                    2
                } else {
                    usize::from(write_mode == "RecorderSubordinate")
                }
            } else {
                4
            }
        );
    }
    args["request"] = json!({"owner":OWNER,"snapshot":schema["snapshot"],"kind":kind,"name":"State","types":[{"kind":"reference","object":"enum:Status"}]});
    if allowed {
        let single = args["request"]["types"].clone();
        for other in ["enum:Other", "catalog:Goods"] {
            args["request"]["types"] = json!([{"kind":"reference","object":"enum:Status"},{"kind":"reference","object":other}]);
            assert!(client.response("metadata/previewCreate", &args)["error"].is_object());
            assert_eq!(fs::read_to_string(&path).unwrap(), before);
        }
        args["request"]["types"] = single;
        let plan = client.request("metadata/previewCreate", &args);
        assert_eq!(fs::read_to_string(&path).unwrap(), before);
        let target = stand.0.join("src/Enums/Status.xml");
        let original = fs::read_to_string(&target).unwrap();
        fs::write(&target, format!("{original}<!-- stale -->")).unwrap();
        args["prepared"] = plan["prepared"].clone();
        assert!(client.response("metadata/create", &args)["error"].is_object());
        assert_eq!(fs::read_to_string(&path).unwrap(), before);
        fs::write(&target, original).unwrap();
        client.request("metadata/create", &args);
        assert!(
            fs::read_to_string(&path)
                .unwrap()
                .contains("<v8:Type>cfg:EnumRef.Status</v8:Type>")
        );
    } else {
        assert!(client.response("metadata/previewCreate", &args)["error"].is_object());
        assert_eq!(fs::read_to_string(&path).unwrap(), before);
    }
    client.finish();
}

#[test]
fn recorder_enum_resources_are_scoped_and_preserve_existing_choices() {
    for period in ["Day", "Second"] {
        for (kind, mixed, allowed) in [
            ("resource", false, true),
            ("resource", true, false),
            ("dimension", false, period == "Day"),
        ] {
            // Only Day offers the independently verified direct EnumRef key.
            check_periodic_enum_resources(period, "RecorderSubordinate", kind, mixed, allowed);
        }
    }
}

#[test]
fn recorder_boolean_resources_are_scoped_and_apply_exact_preview() {
    for (period, mixed, kind, allowed) in [
        ("Day", false, "resource", true),
        ("Second", false, "resource", true),
        ("Day", true, "resource", false),
        ("Second", true, "resource", false),
        ("Second", false, "dimension", true),
        ("Day", false, "dimension", false),
    ] {
        let stand = named_dimension_fixture();
        let path = stand.0.join("src/InformationRegisters/Codes.xml");
        let before=fs::read_to_string(&path).unwrap().replace("Nonperiodical",period).replace("Independent","RecorderSubordinate").replace("</WriteMode>","</WriteMode><MainFilterOnPeriod>false</MainFilterOnPeriod><EnableTotalsSliceFirst>false</EnableTotalsSliceFirst><EnableTotalsSliceLast>false</EnableTotalsSliceLast>");
        fs::write(&path, &before).unwrap();
        if mixed {
            let config = stand.0.join("src/Configuration.xml");
            fs::write(
                &config,
                fs::read_to_string(&config).unwrap().replace("2.20", "2.22"),
            )
            .unwrap();
        }
        let mut client = Client::new(&stand.0, "ru");
        client.request("initialize",&json!({"apiVersion":{"major":1,"minor":133},"client":{"name":"recorder-boolean","version":"1"},"allowPropertyEdits":true}));
        let session=client.request("workspace/open",&json!({"start":{"value":stand.0,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false}));
        let project = &session["projects"][0];
        let mut args = json!({"sessionId":session["sessionId"],"projectId":project["projectId"],"generation":project["generation"],"owner":OWNER,"kind":kind});
        let schema = client.request("metadata/creationSchema", &args);
        let choices = schema["capabilities"]["primitiveTypes"].as_array().unwrap();
        assert_eq!(
            choices.iter().any(|c| c["default"]["kind"] == "boolean"),
            allowed
        );
        args["request"] = json!({"owner":OWNER,"snapshot":schema["snapshot"],"kind":kind,"name":"Flag","types":[{"kind":"boolean"}]});
        if allowed {
            assert!(choices.iter().any(|c| c["default"]["kind"] == "date"));
            assert_eq!(
                choices.iter().any(|c| c["default"]["kind"] == "number"),
                kind == "resource" || period == "Second"
            );
            let original = args["request"]["types"].clone();
            args["request"]["types"] =
                json!([{"kind":"boolean"},{"kind":"reference","object":"catalog:Goods"}]);
            assert!(client.response("metadata/previewCreate", &args)["error"].is_object());
            args["request"]["types"] = original;
            let plan = client.request("metadata/previewCreate", &args);
            assert_eq!(fs::read_to_string(&path).unwrap(), before);
            args["prepared"] = plan["prepared"].clone();
            client.request("metadata/create", &args);
            assert!(
                fs::read_to_string(&path)
                    .unwrap()
                    .contains("<v8:Type>xs:boolean</v8:Type>")
            );
        } else {
            assert!(client.response("metadata/previewCreate", &args)["error"].is_object());
            assert_eq!(fs::read_to_string(&path).unwrap(), before);
        }
        client.finish();
    }
}

#[test]
fn independent_periodic_string_rpc_offers_variable_only_and_rejects_fixed() {
    for (period, mixed, kind, allowed) in [
        ("Day", false, "resource", true),
        ("Second", false, "resource", true),
        ("Day", true, "resource", false),
        ("Second", false, "dimension", false),
    ] {
        check_periodic_string_field(period, "Independent", mixed, kind, None, allowed, 133);
    }
}

#[test]
fn recorder_string_rpc_is_variable_bounded_and_rejects_unverified_profiles() {
    for period in [
        "Nonperiodical",
        "Day",
        "Month",
        "RecorderPosition",
        "Second",
    ] {
        check_periodic_string_field(
            period,
            "RecorderSubordinate",
            false,
            "resource",
            None,
            true,
            133,
        );
    }
    for (mixed, kind, flag) in [
        (true, "resource", None),
        (false, "dimension", None),
        (false, "attribute", None),
        (false, "resource", Some("MainFilterOnPeriod")),
        (false, "resource", Some("EnableTotalsSliceFirst")),
        (false, "resource", Some("EnableTotalsSliceLast")),
    ] {
        check_periodic_string_field(
            "Second",
            "RecorderSubordinate",
            mixed,
            kind,
            flag,
            false,
            133,
        );
    }
}

#[test]
fn periodic_attribute_strings_require_verified_flags_and_variable_length() {
    for (mode, period, main, minor) in [
        ("Independent", "Second", false, 132),
        ("Independent", "Second", true, 133),
        ("Independent", "Day", false, 133),
        ("Independent", "Day", true, 133),
        ("Independent", "Month", true, 133),
        ("RecorderSubordinate", "Day", false, 133),
        ("RecorderSubordinate", "Month", false, 133),
        ("RecorderSubordinate", "RecorderPosition", false, 133),
    ] {
        check_periodic_string_field(
            period,
            mode,
            false,
            "attribute",
            main.then_some("MainFilterOnPeriod"),
            true,
            minor,
        );
    }
    for (period, mode, mixed, flag) in [
        ("Month", "Independent", false, None),
        ("Second", "Independent", true, None),
        ("Day", "RecorderSubordinate", true, None),
        (
            "Day",
            "RecorderSubordinate",
            false,
            Some("MainFilterOnPeriod"),
        ),
        ("Day", "Independent", false, Some("EnableTotalsSliceFirst")),
        ("Day", "Independent", false, Some("EnableTotalsSliceLast")),
        (
            "Month",
            "RecorderSubordinate",
            false,
            Some("EnableTotalsSliceFirst"),
        ),
        (
            "RecorderPosition",
            "RecorderSubordinate",
            false,
            Some("EnableTotalsSliceLast"),
        ),
    ] {
        check_periodic_string_field(period, mode, mixed, "attribute", flag, false, 133);
    }
}

fn check_periodic_string_field(
    period: &str,
    write_mode: &str,
    mixed: bool,
    kind: &str,
    enabled_flag: Option<&str>,
    allowed: bool,
    minor: u32,
) {
    let (stand, path, mut before) = periodic_field_fixture(period, write_mode, enabled_flag, mixed);
    let mut client = Client::new(&stand.0, "ru");
    client.request("initialize",&json!({"apiVersion":{"major":1,"minor":minor},"client":{"name":"periodic-string","version":"1"},"allowPropertyEdits":true}));
    let session=client.request("workspace/open",&json!({"start":{"value":stand.0,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false}));
    let project = &session["projects"][0];
    let mut args = json!({"sessionId":session["sessionId"],"projectId":project["projectId"],"generation":project["generation"],"owner":OWNER,"kind":kind});
    let schema = client.request("metadata/creationSchema", &args);
    let dates = if kind == "attribute" && !mixed {
        periodic_attribute_date_fractions(write_mode, period, enabled_flag)
    } else {
        &[]
    };
    let (boolean, numbers) = periodic_sample::SCALARS
        .iter()
        .find(|&&(mode, owner_period, main, ..)| {
            kind == "attribute"
                && !mixed
                && (mode, owner_period, main.then_some("MainFilterOnPeriod"))
                    == (write_mode, period, enabled_flag)
        })
        .map_or((false, &[][..]), |&(.., allowed, tuples)| (allowed, tuples));
    assert_string_choices(
        &schema["capabilities"],
        kind,
        write_mode == "RecorderSubordinate"
            || matches!(period, "Day" | "Month" | "Second")
            || (period == "Year" && enabled_flag == Some("MainFilterOnPeriod")),
        allowed,
        dates,
        boolean,
        numbers,
    );
    if kind == "attribute" {
        let catalog_allowed =
            !mixed && PERIODIC_CATALOG_ATTRIBUTES.contains(&(write_mode, period, enabled_flag));
        let references = schema["references"].as_array().unwrap();
        assert_eq!(references.len(), usize::from(catalog_allowed));
        if catalog_allowed {
            assert_eq!(references[0]["object"], "catalog:Goods");
        }
        assert_eq!(schema["kinds"], json!(["attribute"]));
    }
    if allowed {
        assert_unrelated_string_length_modes(&mut client, &args);
    }
    args["request"] =
        json!({"owner":OWNER,"snapshot":schema["snapshot"],"kind":kind,"name":"Text"});
    for types in rejected_string_field_types(kind == "attribute" && allowed, dates, boolean) {
        args["request"]["types"] = types;
        assert!(client.response("metadata/previewCreate", &args)["error"].is_object());
        assert_eq!(fs::read_to_string(&path).unwrap(), before);
    }
    for length in [0, 1, 1024] {
        args["request"]["name"] = json!(format!("Text{length}"));
        args["request"]["types"] = json!([{"kind":"string","length":length,"fixed":false}]);
        if allowed {
            let plan = client.request("metadata/previewCreate", &args);
            assert_eq!(fs::read_to_string(&path).unwrap(), before);
            args["prepared"] = plan["prepared"].clone();
            if write_mode == "RecorderSubordinate" && period == "RecorderPosition" && length == 0 {
                let stale = format!("{before}<!-- stale -->");
                fs::write(&path, &stale).unwrap();
                assert!(client.response("metadata/create", &args)["error"].is_object());
                assert_eq!(fs::read_to_string(&path).unwrap(), stale);
                fs::write(&path, &before).unwrap();
            }
            let applied = client.request("metadata/create", &args);
            args["generation"] = applied["generation"].clone();
            let next = client.request("metadata/creationSchema", &args);
            args["request"]["snapshot"] = next["snapshot"].clone();
            before = fs::read_to_string(&path).unwrap();
            let field = before
                .split_once(&format!("<Name>Text{length}</Name>"))
                .unwrap()
                .1
                .split_once(if kind == "attribute" {
                    "</Attribute>"
                } else {
                    "</Resource>"
                })
                .unwrap()
                .0;
            assert!(field.contains("<v8:Type>xs:string</v8:Type>"));
            assert!(field.contains(&format!("<v8:Length>{length}</v8:Length>")));
            assert!(field.contains("<v8:AllowedLength>Variable</v8:AllowedLength>"));
            assert!(field.contains("<Indexing>DontIndex</Indexing>"));
        } else {
            assert!(client.response("metadata/previewCreate", &args)["error"].is_object());
            assert_eq!(fs::read_to_string(&path).unwrap(), before);
        }
    }
    client.finish();
}

fn assert_unrelated_string_length_modes(client: &mut Client, args: &serde_json::Value) {
    let mut unrelated_args = args.clone();
    unrelated_args["owner"] = json!("catalog:Goods");
    unrelated_args["kind"] = json!("attribute");
    let unrelated = client.request("metadata/creationSchema", &unrelated_args);
    let modes = unrelated["capabilities"]["allowedLength"]
        .as_array()
        .unwrap();
    assert_eq!(modes.len(), 2);
    assert!(modes.iter().any(|mode| mode["value"] == true));
}

fn rejected_string_field_types(
    attribute: bool,
    date_fractions: &[&str],
    boolean: bool,
) -> Vec<serde_json::Value> {
    let mut rejected = vec![
        json!([{"kind":"string","length":20,"fixed":true}]),
        json!([{"kind":"string","length":1025,"fixed":false}]),
        json!([{"kind":"string","length":20,"fixed":false},{"kind":"boolean"}]),
        json!([{"kind":"string","length":20,"fixed":false},{"kind":"reference","object":"catalog:Goods"}]),
    ];
    if attribute {
        rejected.extend([
            json!([{"kind":"uuid"}]),
            json!([{"kind":"valueStorage"}]),
            json!([{"kind":"reference","object":"defined-type:SharedReference"}]),
        ]);
        rejected.push(json!([{"kind":"number","digits":11,"fractionDigits":0}]));
    }
    if attribute && !boolean {
        rejected.push(json!([{"kind":"boolean"}]));
    }
    if attribute && !date_fractions.contains(&"dateTime") {
        rejected.push(json!([{"kind":"date","fractions":"dateTime"}]));
    }
    rejected
}

fn assert_string_choices(
    caps: &serde_json::Value,
    field_kind: &str,
    resource_date: bool,
    allowed: bool,
    dates: &[&str],
    boolean: bool,
    numbers: &[(u32, u32, bool)],
) {
    let choices = caps["primitiveTypes"].as_array().unwrap();
    let has_type = |kind: &str| choices.iter().any(|c| c["default"]["kind"] == kind);
    assert_eq!(has_type("string"), allowed);
    if field_kind == "attribute" {
        assert_eq!(has_type("date"), !dates.is_empty());
        assert_eq!(has_type("boolean"), boolean);
        assert_eq!(has_type("number"), !numbers.is_empty());
        assert_eq!(caps.get("numberQualifiers").is_some(), !numbers.is_empty());
    }
    if allowed {
        if field_kind == "attribute" {
            assert_eq!(
                choices.len(),
                1 + usize::from(!dates.is_empty())
                    + usize::from(boolean)
                    + usize::from(!numbers.is_empty())
            );
        } else {
            assert!(has_type("boolean") && has_type("number"));
            assert_eq!(has_type("date"), resource_date);
        }
        assert_eq!(caps["stringFixedSupported"], false);
        assert_eq!(caps["limits"]["stringLengthMin"], 0);
        assert_eq!(caps["limits"]["stringLengthMax"], 1024);
        let modes = caps["allowedLength"].as_array().unwrap();
        assert_eq!(modes.len(), 1);
        assert_eq!(modes[0]["value"], false);
    }
}

fn periodic_field_fixture(
    period: &str,
    write_mode: &str,
    enabled_flag: Option<&str>,
    mixed: bool,
) -> (support::TestDir, std::path::PathBuf, String) {
    let stand = named_dimension_fixture();
    let path = stand.0.join("src/InformationRegisters/Codes.xml");
    let mut before = fs::read_to_string(&path)
        .unwrap()
        .replace("Nonperiodical", period)
        .replace("Independent", write_mode)
        .replace(
            "</WriteMode>",
            concat!(
                "</WriteMode><MainFilterOnPeriod>false</MainFilterOnPeriod>",
                "<EnableTotalsSliceFirst>false</EnableTotalsSliceFirst>",
                "<EnableTotalsSliceLast>false</EnableTotalsSliceLast>"
            ),
        );
    if let Some(flag) = enabled_flag {
        before = before.replace(&format!("{flag}>false"), &format!("{flag}>true"));
    }
    fs::write(&path, &before).unwrap();
    if mixed {
        let config = stand.0.join("src/Configuration.xml");
        fs::write(
            &config,
            fs::read_to_string(&config).unwrap().replace("2.20", "2.22"),
        )
        .unwrap();
    }
    (stand, path, before)
}

const PERIODIC_CATALOG_ATTRIBUTES: &[(&str, &str, Option<&str>)] = &[
    ("Independent", "Day", Some("MainFilterOnPeriod")),
    ("RecorderSubordinate", "Day", None),
    ("RecorderSubordinate", "Month", None),
    ("RecorderSubordinate", "Second", None),
    ("RecorderSubordinate", "RecorderPosition", None),
    (
        "RecorderSubordinate",
        "RecorderPosition",
        Some("EnableTotalsSliceFirst"),
    ),
    (
        "RecorderSubordinate",
        "RecorderPosition",
        Some("EnableTotalsSliceLast"),
    ),
];

#[test]
fn periodic_catalog_attribute_rpc_is_limited_to_verified_profiles() {
    for &(mode, period, flag) in PERIODIC_CATALOG_ATTRIBUTES {
        check_periodic_catalog_attribute(mode, period, flag, false, true);
    }
    for (mode, period, flag, mixed) in [
        ("Independent", "Day", None, false),
        ("Independent", "Month", Some("MainFilterOnPeriod"), false),
        (
            "RecorderSubordinate",
            "Second",
            Some("EnableTotalsSliceFirst"),
            false,
        ),
        ("RecorderSubordinate", "Day", None, true),
    ] {
        check_periodic_catalog_attribute(mode, period, flag, mixed, false);
    }
}

fn check_periodic_catalog_attribute(
    mode: &str,
    period: &str,
    enabled_flag: Option<&str>,
    mixed: bool,
    allowed: bool,
) {
    let (stand, path, before) = periodic_field_fixture(period, mode, enabled_flag, mixed);
    // A valid descriptor without a root declaration must not become a candidate.
    fs::write(
        stand.0.join("src/Catalogs/Orphan.xml"),
        descriptor(
            "Catalog",
            "55555555-5555-4555-8555-555555555555",
            "Orphan",
            "",
            "",
        ),
    )
    .unwrap();
    let mut client = Client::new(&stand.0, "en");
    client.request("initialize", &json!({"apiVersion":{"major":1,"minor":133},"client":{"name":"periodic-catalog-attribute","version":"1"},"allowPropertyEdits":true}));
    let session = client.request("workspace/open", &json!({"start":{"value":stand.0,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false}));
    let project = &session["projects"][0];
    let mut args = json!({"sessionId":session["sessionId"],"projectId":project["projectId"],"generation":project["generation"],"owner":OWNER,"kind":"attribute"});
    let schema = client.request("metadata/creationSchema", &args);
    let references = schema["references"].as_array().unwrap();
    assert_eq!(
        references.len(),
        usize::from(allowed),
        "{mode}/{period}/{enabled_flag:?}/{mixed}"
    );
    let catalog = json!([{"kind":"reference","object":"catalog:Goods"}]);
    args["request"] = json!({"owner":OWNER,"snapshot":schema["snapshot"],"kind":"attribute","name":"Buyer","types":catalog});
    if allowed {
        assert_eq!(schema["writable"], true);
        assert_eq!(references[0]["object"], "catalog:Goods");
        assert!(
            schema["capabilities"]
                .get("sameFamilyReferenceCombinations")
                .is_none()
        );
        let mut rejected = vec![
            json!([{"kind":"reference","object":"catalog:Orphan"}]),
            json!([{"kind":"reference","object":"defined-type:SharedReference"}]),
            json!([{"kind":"reference","object":"catalog:Goods"},{"kind":"string","length":20}]),
        ];
        if period == "Second" || enabled_flag.is_some_and(|flag| flag.starts_with("EnableTotals")) {
            assert_eq!(schema["capabilities"]["primitiveTypes"], json!([]));
            rejected.push(json!([{"kind":"string","length":20,"fixed":false}]));
        }
        for types in rejected {
            args["request"]["types"] = types;
            assert!(client.response("metadata/previewCreate", &args)["error"].is_object());
            assert_eq!(fs::read_to_string(&path).unwrap(), before);
        }
        args["request"]["types"] = catalog;
        apply_periodic_catalog_attribute(&mut client, &mut args, &stand, &path, &before);
    } else {
        assert!(client.response("metadata/previewCreate", &args)["error"].is_object());
        assert_eq!(fs::read_to_string(&path).unwrap(), before);
    }
    client.finish();
}

fn apply_periodic_catalog_attribute(
    client: &mut Client,
    args: &mut serde_json::Value,
    stand: &support::TestDir,
    path: &std::path::Path,
    before: &str,
) {
    let target = stand.0.join("src/Catalogs/Goods.xml");
    let original = fs::read_to_string(&target).unwrap();
    // Discovery does not validate the descriptor, but preview and apply do.
    fs::write(&target, original.replace("2.20", "2.22")).unwrap();
    assert!(client.response("metadata/previewCreate", args)["error"].is_object());
    fs::write(&target, &original).unwrap();
    let plan = client.request("metadata/previewCreate", args);
    let snapshots = plan["prepared"]["referenceSnapshots"].as_object().unwrap();
    assert_eq!(snapshots.len(), 1);
    assert!(snapshots["catalog:Goods"].is_string());
    assert_eq!(fs::read_to_string(path).unwrap(), before);
    args["prepared"] = plan["prepared"].clone();
    fs::write(&target, format!("{original}<!-- stale -->")).unwrap();
    assert!(client.response("metadata/create", args)["error"].is_object());
    assert_eq!(fs::read_to_string(path).unwrap(), before);
    fs::write(&target, &original).unwrap();
    let result = client.request("metadata/create", args);
    assert_eq!(result["objectId"], format!("{OWNER}/attribute:Buyer"));
    assert_eq!(result["uuid"], plan["prepared"]["identity"]["uuid"]);
    assert_eq!(
        result["snapshot"],
        plan["prepared"]["expectedOutputSnapshot"]
    );
    assert_eq!(fs::read_to_string(&target).unwrap(), original);
    let after = fs::read_to_string(path).unwrap();
    let field = after
        .split_once("<Name>Buyer</Name>")
        .unwrap()
        .1
        .split_once("</Attribute>")
        .unwrap()
        .0;
    assert!(field.contains("<v8:Type>cfg:CatalogRef.Goods</v8:Type>"));
    assert_eq!(field.matches("<v8:Type>").count(), 1);
    assert!(field.contains("<Indexing>DontIndex</Indexing>"));
    assert!(field.contains("<FillChecking>DontCheck</FillChecking>"));
    assert!(!field.contains("TypeSet") && !field.contains("TypeId"));
    if before.contains("<WriteMode>RecorderSubordinate</WriteMode>")
        && before.contains("<InformationRegisterPeriodicity>Day</InformationRegisterPeriodicity>")
    {
        check_new_attribute_index(
            client,
            args,
            &result,
            path,
            &after,
            "IndexWithAdditionalOrder",
        );
    }
}

fn periodic_attribute_date_fractions(
    mode: &str,
    period: &str,
    flag: Option<&str>,
) -> &'static [&'static str] {
    match (mode, period, flag) {
        ("Independent", "Day", None)
        | ("Independent", "Month" | "Quarter", Some("MainFilterOnPeriod")) => &["date"],
        ("Independent", "Second", None) => &["dateTime"],
        ("Independent", "Day", Some("MainFilterOnPeriod"))
        | ("RecorderSubordinate", "RecorderPosition", None) => &["date", "dateTime"],
        _ => &[],
    }
}

fn date_values(capabilities: &serde_json::Value) -> Vec<&str> {
    capabilities["dateFractions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|choice| choice["value"].as_str().unwrap())
        .collect()
}

fn periodic_attribute_client(
    stand: &support::TestDir,
    locale: &str,
    minor: u32,
) -> (Client, serde_json::Value) {
    let mut client = Client::new(&stand.0, locale);
    client.request(
        "initialize",
        &json!({
            "apiVersion":{"major":1,"minor":minor},
            "client":{"name":"periodic-attribute","version":"1"},
            "allowPropertyEdits":true
        }),
    );
    let session = client.request(
        "workspace/open",
        &json!({
            "start":{"value":stand.0,"encoding":"utf-8"},
            "selection":{"kind":"current"},"diskCache":false
        }),
    );
    let project = &session["projects"][0];
    let args = json!({
        "sessionId":session["sessionId"],"projectId":project["projectId"],
        "generation":project["generation"],"owner":OWNER,"kind":"attribute"
    });
    (client, args)
}

#[test]
fn periodic_document_attribute_requires_current_owner_and_selected_document() {
    const ID: &str = "document:Sale";
    for minor in [133, 134] {
        let (stand, path, before) = periodic_field_fixture("Month", "Independent", None, false);
        let src = stand.0.join("src");
        let config = src.join("Configuration.xml");
        let root = fs::read_to_string(&config).unwrap();
        fs::create_dir(src.join("Documents")).unwrap();
        for (name, uuid) in [
            ("Sale", "55555555-5555-4555-8555-555555555555"),
            ("Order", "66666666-6666-4666-8666-666666666666"),
        ] {
            fs::write(
                src.join(format!("Documents/{name}.xml")),
                descriptor("Document", uuid, name, "", ""),
            )
            .unwrap();
        }
        let target = src.join("Documents/Sale.xml");
        let original = fs::read_to_string(&target).unwrap();
        let locale = if minor == 133 { "ru" } else { "en" };
        let (mut client, args) = periodic_attribute_client(&stand, locale, minor);
        let empty = client.request("metadata/creationSchema", &args);
        assert_eq!(empty["references"], json!([]));
        assert_eq!(empty["writable"], false);
        client.finish();

        fs::write(
            &config,
            root.replace(
                "</ChildObjects>",
                "<Document>Sale</Document><Document>Order</Document></ChildObjects>",
            ),
        )
        .unwrap();
        let (mut client, mut args) = periodic_attribute_client(&stand, locale, minor);
        let schema = client.request("metadata/creationSchema", &args);
        assert_eq!(schema.get("xmlContext").is_some(), minor == 134);
        assert_eq!(schema["writable"], true);
        assert_eq!(schema["capabilities"]["primitiveTypes"], json!([]));
        let refs = schema["references"].as_array().unwrap();
        assert_eq!(refs.len(), 2);
        for id in [ID, "document:Order"] {
            assert!(refs.iter().any(|r| r["object"] == id));
        }
        let sale = json!({"kind":"reference","object":ID});
        let order = json!({"kind":"reference","object":"document:Order"});
        args["request"] = json!({
            "owner":OWNER,"snapshot":schema["snapshot"],"kind":"attribute",
            "name":"Basis","types":[sale,order]
        });
        assert!(client.response("metadata/previewCreate", &args)["error"].is_object());
        args["request"]["types"] = json!([sale]);
        let plan = client.request("metadata/previewCreate", &args);
        assert_eq!(
            plan["prepared"]["referenceSnapshots"],
            json!({"document:Sale":eska_project_core::project::metadata_edit::snapshot(&original)})
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), before);
        let expected = reviewed_attribute_output(&before, &plan);
        assert!(expected.contains("<v8:Type>cfg:DocumentRef.Sale</v8:Type>"));
        args["prepared"] = plan["prepared"].clone();
        args["prepared"]["request"]["types"] = json!([order]);
        assert!(client.response("metadata/create", &args)["error"].is_object());
        args["prepared"] = plan["prepared"].clone();
        for (file, text) in [(&target, &original), (&path, &before)] {
            let changed = format!("{text}<!-- stale -->");
            fs::write(file, &changed).unwrap();
            let response = client.response("metadata/create", &args);
            assert_eq!(response["error"]["data"]["kind"], "property_conflict");
            assert_eq!(fs::read_to_string(file).unwrap(), changed);
            fs::write(file, text).unwrap();
            assert_eq!(fs::read_to_string(&path).unwrap(), before);
        }
        let result = client.request("metadata/create", &args);
        assert_eq!(result["objectId"], format!("{OWNER}/attribute:Basis"));
        assert_eq!(result["uuid"], plan["prepared"]["identity"]["uuid"]);
        assert_eq!(
            result["snapshot"],
            plan["prepared"]["expectedOutputSnapshot"]
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), expected);
        assert_eq!(fs::read_to_string(target).unwrap(), original);
        client.finish();
    }
}

#[test]
fn periodic_attribute_dates_discover_exact_fractions_and_replay_reviewed_plan() {
    for (mode, period, flag, locale) in [
        ("Independent", "Day", None, "ru"),
        ("Independent", "Day", Some("MainFilterOnPeriod"), "en"),
        ("RecorderSubordinate", "RecorderPosition", None, "ru"),
    ] {
        let (stand, path, mut before) = periodic_field_fixture(period, mode, flag, false);
        let (mut client, mut args) = periodic_attribute_client(&stand, locale, 133);
        let schema = client.request("metadata/creationSchema", &args);
        let fractions = periodic_attribute_date_fractions(mode, period, flag);
        let caps = &schema["capabilities"];
        assert_eq!(date_values(caps), fractions);
        let choices = caps["primitiveTypes"].as_array().unwrap();
        let date = choices
            .iter()
            .find(|choice| choice["default"]["kind"] == "date")
            .unwrap();
        let default = if fractions.contains(&"dateTime") {
            "dateTime"
        } else {
            "date"
        };
        assert_eq!(date["default"], json!({"kind":"date","fractions":default}));
        assert!(
            choices
                .iter()
                .any(|choice| choice["default"]["kind"] == "string")
        );
        assert_eq!(caps["stringFixedSupported"], false);
        args["request"] = json!({"owner":OWNER,"snapshot":schema["snapshot"],"kind":"attribute","name":"Appointment"});
        for types in [
            json!([{"kind":"date","fractions":"time"}]),
            json!([{"kind":"date","fractions":default},{"kind":"string","length":20}]),
            json!([{"kind":"uuid"}]),
        ] {
            args["request"]["types"] = types;
            assert!(client.response("metadata/previewCreate", &args)["error"].is_object());
            assert_eq!(fs::read_to_string(&path).unwrap(), before);
        }
        for forbidden in ["date", "dateTime"]
            .into_iter()
            .filter(|value| !fractions.contains(value))
        {
            args["request"]["types"] = json!([{"kind":"date","fractions":forbidden}]);
            assert!(client.response("metadata/previewCreate", &args)["error"].is_object());
            assert_eq!(fs::read_to_string(&path).unwrap(), before);
        }
        for fraction in fractions {
            args["request"]["name"] = json!(format!("Appointment{fraction}"));
            args["request"]["types"] = json!([{"kind":"date","fractions":fraction}]);
            let plan = client.request("metadata/previewCreate", &args);
            assert_eq!(fs::read_to_string(&path).unwrap(), before);
            args["prepared"] = plan["prepared"].clone();
            args["prepared"]["request"]["types"] = json!([{"kind":"date","fractions":"time"}]);
            assert!(client.response("metadata/create", &args)["error"].is_object());
            assert_eq!(fs::read_to_string(&path).unwrap(), before);
            args["prepared"] = plan["prepared"].clone();
            let stale = format!("{before}<!-- stale -->");
            fs::write(&path, &stale).unwrap();
            assert!(client.response("metadata/create", &args)["error"].is_object());
            assert_eq!(fs::read_to_string(&path).unwrap(), stale);
            fs::write(&path, &before).unwrap();
            let result = client.request("metadata/create", &args);
            assert_eq!(result["uuid"], plan["prepared"]["identity"]["uuid"]);
            assert_eq!(
                result["snapshot"],
                plan["prepared"]["expectedOutputSnapshot"]
            );
            before = fs::read_to_string(&path).unwrap();
            let marker = format!("<Name>Appointment{fraction}</Name>");
            let field = before
                .split_once(&marker)
                .unwrap()
                .1
                .split_once("</Attribute>")
                .unwrap()
                .0;
            assert!(field.contains("<v8:Type>xs:dateTime</v8:Type>"));
            assert_eq!(field.matches("<v8:Type>").count(), 1);
            let token = if *fraction == "date" {
                "Date"
            } else {
                "DateTime"
            };
            assert!(field.contains(&format!("<v8:DateFractions>{token}</v8:DateFractions>")));
            assert!(field.contains("<Indexing>DontIndex</Indexing>"));
            assert!(field.contains("<FillChecking>DontCheck</FillChecking>"));
            args["generation"] = result["generation"].clone();
            let next = client.request("metadata/creationSchema", &args);
            args["request"]["snapshot"] = next["snapshot"].clone();
        }
        client.finish();
    }
}

#[test]
fn periodic_attribute_last_total_string_is_exact_and_can_be_indexed_after_creation() {
    for (locale, minor) in [("ru", 133), ("en", 134)] {
        let (stand, path, before) =
            periodic_field_fixture("Day", "Independent", Some("MainFilterOnPeriod"), false);
        let before = before.replace("EnableTotalsSliceLast>false", "EnableTotalsSliceLast>true");
        fs::write(&path, &before).unwrap();
        let (mut client, mut args) = periodic_attribute_client(&stand, locale, minor);
        let schema = client.request("metadata/creationSchema", &args);
        let caps = &schema["capabilities"];
        assert_eq!(schema["writable"], true);
        assert_eq!(schema["kinds"], json!(["attribute"]));
        assert_eq!(schema["references"], json!([]));
        let choices = caps["primitiveTypes"].as_array().unwrap();
        assert_eq!(choices.len(), 1);
        let string = json!({"kind":"string","length":120,"fixed":false});
        assert_eq!(choices[0]["default"], string);
        assert_eq!(caps["limits"]["stringLengthMin"], 120);
        assert_eq!(caps["limits"]["stringLengthMax"], 120);
        assert_eq!(caps["stringFixedSupported"], false);
        assert_eq!(caps["allowedLength"].as_array().unwrap().len(), 1);
        assert_eq!(caps["allowedLength"][0]["value"], false);
        args["request"] = json!({
            "owner":OWNER,"snapshot":schema["snapshot"],"kind":"attribute","name":"Text"
        });
        for value in [
            json!({"kind":"string","length":119,"fixed":false}),
            json!({"kind":"string","length":121,"fixed":false}),
            json!({"kind":"string","length":120,"fixed":true}),
        ] {
            args["request"]["types"] = json!([value]);
            assert!(client.response("metadata/previewCreate", &args)["error"].is_object());
            assert_eq!(fs::read(&path).unwrap(), before.as_bytes());
        }
        args["request"]["types"] = json!([string]);
        let plan = client.request("metadata/previewCreate", &args);
        assert_eq!(fs::read(&path).unwrap(), before.as_bytes());
        let expected = reviewed_attribute_output(&before, &plan);
        for token in [
            "<v8:Type>xs:string</v8:Type>",
            "<v8:Length>120</v8:Length>",
            "<v8:AllowedLength>Variable</v8:AllowedLength>",
            "<Indexing>DontIndex</Indexing>",
            "<FillChecking>DontCheck</FillChecking>",
        ] {
            assert!(expected.contains(token), "{token}");
        }
        assert_eq!(expected.matches("<v8:Type>").count(), 1);
        assert!(!expected.contains("TypeSet"));
        args["prepared"] = plan["prepared"].clone();
        let created = client.request("metadata/create", &args);
        assert_eq!(created["objectId"], format!("{OWNER}/attribute:Text"));
        assert_eq!(created["uuid"], plan["prepared"]["identity"]["uuid"]);
        assert_eq!(
            created["snapshot"],
            plan["prepared"]["expectedOutputSnapshot"]
        );
        assert_eq!(fs::read(&path).unwrap(), expected.as_bytes());
        args["generation"] = created["generation"].clone();
        assert_eq!(
            client.response("metadata/previewCreate", &args)["error"]["data"]["kind"],
            "property_conflict"
        );
        assert_eq!(fs::read(&path).unwrap(), expected.as_bytes());
        check_new_attribute_index(&mut client, &args, &created, &path, &expected, "Index");
        client.finish();
    }
}

fn check_new_attribute_index(
    client: &mut Client,
    args: &serde_json::Value,
    created: &serde_json::Value,
    path: &std::path::Path,
    expected: &str,
    value: &str,
) {
    let mut edit = json!({
        "sessionId":args["sessionId"],"projectId":args["projectId"],
        "generation":created["generation"],"objectId":created["objectId"]
    });
    let info = client.request("metadata/propertyEditing", &edit);
    assert_eq!(info["writable"], true);
    assert_eq!(info["snapshot"], created["snapshot"]);
    let field = info["fields"]
        .as_array()
        .unwrap()
        .iter()
        .find(|field| field["schema"]["domain"] == "Indexing")
        .unwrap();
    assert_eq!(field["value"], "DontIndex");
    assert!(
        field["schema"]["values"]
            .as_array()
            .unwrap()
            .contains(&json!(value))
    );
    edit["snapshot"] = info["snapshot"].clone();
    edit["path"] = field["path"].clone();
    edit["change"] = json!({"kind":"text","value":value});
    let preview = client.request("metadata/previewProperty", &edit);
    assert_eq!(preview["valid"], true);
    assert_eq!(preview["changed"], true);
    assert_eq!(preview["changes"].as_array().unwrap().len(), 1);
    assert_eq!(preview["changes"][0]["replacement"], value);
    assert_eq!(fs::read(path).unwrap(), expected.as_bytes());
    let updated = expected.replace(
        "<Indexing>DontIndex</Indexing>",
        &format!("<Indexing>{value}</Indexing>"),
    );
    let result = client.request("metadata/updateProperty", &edit);
    assert_eq!(fs::read(path).unwrap(), updated.as_bytes());
    assert_eq!(
        result["editing"]["snapshot"],
        eska_project_core::project::metadata_edit::snapshot(&updated)
    );
    edit["generation"] = result["generation"].clone();
    for method in ["metadata/previewProperty", "metadata/updateProperty"] {
        assert_eq!(
            client.response(method, &edit)["error"]["data"]["kind"],
            "property_conflict"
        );
        assert_eq!(fs::read(path).unwrap(), updated.as_bytes());
    }
}

#[test]
fn periodic_attribute_date_rpc_rejects_unverified_profiles() {
    for (mode, period, flag, mixed, owner_version) in [
        ("Independent", "Month", None, false, false),
        (
            "Independent",
            "Second",
            Some("MainFilterOnPeriod"),
            false,
            false,
        ),
        ("RecorderSubordinate", "Day", None, false, false),
        (
            "RecorderSubordinate",
            "RecorderPosition",
            Some("MainFilterOnPeriod"),
            false,
            false,
        ),
        (
            "Independent",
            "Day",
            Some("EnableTotalsSliceFirst"),
            false,
            false,
        ),
        (
            "RecorderSubordinate",
            "RecorderPosition",
            Some("EnableTotalsSliceLast"),
            false,
            false,
        ),
        ("Independent", "Day", None, true, false),
        ("Independent", "Day", None, false, true),
    ] {
        let (stand, path, mut before) = periodic_field_fixture(period, mode, flag, mixed);
        if owner_version {
            before = before.replace("2.20", "2.22");
            fs::write(&path, &before).unwrap();
        }
        let (mut client, mut args) = periodic_attribute_client(&stand, "en", 133);
        let schema = client.request("metadata/creationSchema", &args);
        assert!(
            !schema["capabilities"]["primitiveTypes"]
                .as_array()
                .unwrap()
                .iter()
                .any(|choice| choice["default"]["kind"] == "date")
        );
        assert_eq!(
            date_values(&schema["capabilities"]),
            ["date", "time", "dateTime"]
        );
        for fraction in ["date", "time", "dateTime"] {
            args["request"] = json!({"owner":OWNER,"snapshot":schema["snapshot"],"kind":"attribute","name":"Appointment","types":[{"kind":"date","fractions":fraction}]});
            assert!(client.response("metadata/previewCreate", &args)["error"].is_object());
            assert_eq!(fs::read_to_string(&path).unwrap(), before);
        }
        client.finish();
    }
}

#[test]
fn periodic_attribute_booleans_negotiate_context_and_apply_only_reviewed_plans() {
    for minor in [133, 134, 135] {
        for &(mode, period, main, supported, _) in periodic_sample::SCALARS {
            if !supported {
                continue;
            }
            let flag = main.then_some("MainFilterOnPeriod");
            let (stand, path, before) = periodic_field_fixture(period, mode, flag, false);
            let locale = if minor == 133 { "ru" } else { "en" };
            let (mut client, mut args) = periodic_attribute_client(&stand, locale, minor);
            let schema = client.request("metadata/creationSchema", &args);
            if minor == 135 {
                let mut query = args.clone();
                query.as_object_mut().unwrap().remove("kind");
                query["allKinds"] = json!(true);
                let all = client.request("metadata/creationSchema", &query);
                periodic_sample::assert_all_kinds(&schema, &all);
            }
            assert_boolean_choice(&schema, true);
            assert_eq!(schema["writable"], true);
            if minor == 133 {
                assert!(schema.get("xmlContext").is_none());
            } else {
                let context = &schema["xmlContext"];
                assert_eq!(context["rootXmlVersion"], "2.20");
                assert_eq!(context["targetXmlVersion"], "2.20");
                assert_eq!(context["mixedXml"], false);
                assert_eq!(context["profileOrigin"], "fallbackMissing");
            }
            args["request"] = json!({"owner":OWNER,"snapshot":schema["snapshot"],"kind":"attribute","name":"Confirmed","types":[{"kind":"boolean"}]});
            let plan = client.request("metadata/previewCreate", &args);
            assert_eq!(fs::read_to_string(&path).unwrap(), before);
            for (field, value) in [
                (
                    "types",
                    json!([{"kind":"boolean"},{"kind":"string","length":20}]),
                ),
                ("name", json!("ChangedAfterReview")),
            ] {
                args["prepared"] = plan["prepared"].clone();
                args["prepared"]["request"][field] = value;
                assert!(client.response("metadata/create", &args)["error"].is_object());
                assert_eq!(fs::read_to_string(&path).unwrap(), before);
            }
            args["prepared"] = plan["prepared"].clone();
            let root = stand.0.join("src/Configuration.xml");
            for source in [&path, &root] {
                let original = fs::read_to_string(source).unwrap();
                let stale = if source == &root {
                    original.replace("2.20", "2.22")
                } else {
                    format!("{original}<!-- stale -->")
                };
                fs::write(source, &stale).unwrap();
                assert!(client.response("metadata/create", &args)["error"].is_object());
                assert_eq!(fs::read_to_string(source).unwrap(), stale);
                if source != &path {
                    assert_eq!(fs::read_to_string(&path).unwrap(), before);
                }
                fs::write(source, original).unwrap();
            }
            let result = client.request("metadata/create", &args);
            assert_eq!(result["objectId"], format!("{OWNER}/attribute:Confirmed"));
            assert_eq!(result["uuid"], plan["prepared"]["identity"]["uuid"]);
            assert_eq!(
                result["snapshot"],
                plan["prepared"]["expectedOutputSnapshot"]
            );
            let after = fs::read_to_string(&path).unwrap();
            let field = after
                .split_once("<Name>Confirmed</Name>")
                .unwrap()
                .1
                .split_once("</Attribute>")
                .unwrap()
                .0;
            assert!(field.contains("<v8:Type>xs:boolean</v8:Type>"));
            assert_eq!(field.matches("<v8:Type>").count(), 1);
            assert!(field.contains("<Indexing>DontIndex</Indexing>"));
            assert!(field.contains("<FillChecking>DontCheck</FillChecking>"));
            for unexpected in ["Qualifiers", "TypeSet", "TypeId"] {
                assert!(!field.contains(unexpected));
            }
            client.finish();
        }
    }
}

fn assert_boolean_choice(schema: &serde_json::Value, allowed: bool) {
    let choices = schema["capabilities"]["primitiveTypes"].as_array().unwrap();
    assert_eq!(
        choices
            .iter()
            .any(|choice| choice["default"] == json!({"kind":"boolean"})),
        allowed
    );
}

#[test]
fn periodic_attribute_booleans_reject_unverified_profiles() {
    for minor in [133, 134] {
        for (mode, period, flag) in [
            ("Independent", "Month", None),
            ("Independent", "Quarter", Some("MainFilterOnPeriod")),
            ("Independent", "Second", Some("MainFilterOnPeriod")),
            ("RecorderSubordinate", "Month", None),
            ("RecorderSubordinate", "Second", None),
            ("RecorderSubordinate", "Day", Some("MainFilterOnPeriod")),
            (
                "RecorderSubordinate",
                "RecorderPosition",
                Some("EnableTotalsSliceFirst"),
            ),
            (
                "RecorderSubordinate",
                "RecorderPosition",
                Some("EnableTotalsSliceLast"),
            ),
        ] {
            let (stand, path, before) = periodic_field_fixture(period, mode, flag, false);
            let (mut client, mut args) = periodic_attribute_client(&stand, "en", minor);
            let schema = client.request("metadata/creationSchema", &args);
            assert_boolean_choice(&schema, false);
            args["request"] = json!({"owner":OWNER,"snapshot":schema["snapshot"],"kind":"attribute","name":"Confirmed","types":[{"kind":"boolean"}]});
            assert!(client.response("metadata/previewCreate", &args)["error"].is_object());
            assert_eq!(fs::read_to_string(path).unwrap(), before);
            client.finish();
        }
    }
}

fn number_type(digits: u32, fraction: u32, non_negative: bool) -> serde_json::Value {
    json!({"kind":"number","digits":digits,"fractionDigits":fraction,"nonNegative":non_negative})
}

fn assert_number_schema(schema: &serde_json::Value, tuples: &[(u32, u32, bool)], minor: u32) {
    let caps = &schema["capabilities"];
    let choices: Vec<_> = caps["primitiveTypes"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|choice| choice["default"]["kind"] == "number")
        .collect();
    assert_eq!(choices.len(), 1);
    let (digits, fraction, non_negative) = tuples[0];
    assert_eq!(
        choices[0]["default"],
        number_type(digits, fraction, non_negative)
    );
    let qualifiers: Vec<_> = tuples.iter().map(|&(digits, fraction, non_negative)| {
        json!({"digits":digits,"fractionDigits":fraction,"nonNegative":non_negative})
    }).collect();
    assert_eq!(caps["numberQualifiers"], json!(qualifiers));
    assert_eq!(schema["writable"], true);
    if minor == 133 {
        assert!(schema.get("xmlContext").is_none());
    } else {
        assert_eq!(schema["xmlContext"]["rootXmlVersion"], "2.20");
        assert_eq!(schema["xmlContext"]["targetXmlVersion"], "2.20");
        assert_eq!(schema["xmlContext"]["mixedXml"], false);
    }
}

fn reviewed_attribute_output(before: &str, plan: &serde_json::Value) -> String {
    let mut expected = before.to_owned();
    let changes = plan["changes"].as_array().unwrap();
    assert_eq!(changes.len(), 1);
    let change = &changes[0];
    assert_eq!(change["range"]["start"], change["range"]["end"]);
    let start = usize::try_from(change["range"]["start"].as_u64().unwrap()).unwrap();
    expected.insert_str(start, change["replacement"].as_str().unwrap());
    expected
}

fn reject_number_plan_tampering(
    client: &mut Client,
    args: &mut serde_json::Value,
    plan: &serde_json::Value,
    path: &std::path::Path,
    before: &str,
) {
    for (field, value) in [
        ("types", json!([number_type(11, 0, false)])),
        ("name", json!("ChangedAfterReview")),
    ] {
        args["prepared"] = plan["prepared"].clone();
        args["prepared"]["request"][field] = value;
        assert!(client.response("metadata/create", args)["error"].is_object());
        assert_eq!(fs::read(path).unwrap(), before.as_bytes());
    }
    args["prepared"] = plan["prepared"].clone();
    args["prepared"]["expectedOutputSnapshot"] = json!("tampered");
    assert!(client.response("metadata/create", args)["error"].is_object());
    assert_eq!(fs::read(path).unwrap(), before.as_bytes());
    args["prepared"] = plan["prepared"].clone();
}

fn assert_number_xml(output: &str, name: &str, tuple: (u32, u32, bool)) {
    let (digits, fraction, non_negative) = tuple;
    let field = output
        .split_once(&format!("<Name>{name}</Name>"))
        .unwrap()
        .1
        .split_once("</Attribute>")
        .unwrap()
        .0;
    for token in [
        "<v8:Type>xs:decimal</v8:Type>".to_owned(),
        format!("<v8:Digits>{digits}</v8:Digits>"),
        format!("<v8:FractionDigits>{fraction}</v8:FractionDigits>"),
        format!(
            "<v8:AllowedSign>{}</v8:AllowedSign>",
            if non_negative { "Nonnegative" } else { "Any" }
        ),
        "<Indexing>DontIndex</Indexing>".to_owned(),
        "<FillChecking>DontCheck</FillChecking>".to_owned(),
    ] {
        assert!(field.contains(&token), "{token}");
    }
    assert_eq!(field.matches("<v8:Type>").count(), 1);
}

#[test]
fn periodic_attribute_numbers_discover_exact_tuples_and_apply_reviewed_bytes() {
    for minor in [133, 134] {
        for &(mode, period, main, _, tuples) in periodic_sample::SCALARS {
            if tuples.is_empty() {
                continue;
            }
            let flag = main.then_some("MainFilterOnPeriod");
            let (stand, path, mut before) = periodic_field_fixture(period, mode, flag, false);
            let (mut client, mut args) =
                periodic_attribute_client(&stand, if minor == 133 { "ru" } else { "en" }, minor);
            if mode == "RecorderSubordinate" {
                let schema = client.request("metadata/creationSchema", &args);
                let (digits, fraction, sign) = periodic_sample::INVALID_NUMBER_TUPLE;
                let mut invalid = args.clone();
                invalid["request"] = json!({
                    "owner":OWNER, "snapshot":schema["snapshot"], "kind":"attribute",
                    "name":"InvalidTuple", "types":[number_type(digits, fraction, sign)]
                });
                let refusal = client.response("metadata/previewCreate", &invalid);
                assert_eq!(refusal["error"]["data"]["kind"], "creation_invalid");
                assert_eq!(
                    refusal["error"]["data"]["details"]["reason"],
                    "number_qualifiers"
                );
                assert_eq!(fs::read_to_string(&path).unwrap(), before);
            }
            for (index, &(digits, fraction, non_negative)) in tuples.iter().enumerate() {
                let schema = client.request("metadata/creationSchema", &args);
                assert_number_schema(&schema, tuples, minor);
                let name = format!("Amount{index}");
                args["request"] = json!({"owner":OWNER,"snapshot":schema["snapshot"],"kind":"attribute","name":name,"types":[number_type(digits, fraction, non_negative)]});
                let plan = client.request("metadata/previewCreate", &args);
                assert_eq!(fs::read(&path).unwrap(), before.as_bytes());
                let expected = reviewed_attribute_output(&before, &plan);
                reject_number_plan_tampering(&mut client, &mut args, &plan, &path, &before);
                let applied = client.request("metadata/create", &args);
                assert_eq!(applied["uuid"], plan["prepared"]["identity"]["uuid"]);
                assert_eq!(
                    applied["snapshot"],
                    plan["prepared"]["expectedOutputSnapshot"]
                );
                assert_eq!(fs::read(&path).unwrap(), expected.as_bytes());
                assert_number_xml(&expected, &name, (digits, fraction, non_negative));
                before = expected;
                assert_ne!(applied["generation"], args["generation"]);
                args["generation"] = applied["generation"].clone();
            }
            client.finish();
        }
    }
}

#[test]
fn periodic_attribute_numbers_reject_unverified_profiles_and_versions() {
    for minor in [133, 134] {
        let recorder = "RecorderSubordinate";
        let position = "RecorderPosition";
        let filter = Some("MainFilterOnPeriod");
        for (mode, period, flag, mixed, owner_version) in [
            ("Independent", "Day", None, false, false),
            ("Independent", "Month", None, false, false),
            ("Independent", "Quarter", filter, false, false),
            ("Independent", "Second", filter, false, false),
            (recorder, "Day", None, false, false),
            (recorder, "Month", None, false, false),
            (recorder, "Second", None, false, false),
            (recorder, position, filter, false, false),
            (
                recorder,
                position,
                Some("EnableTotalsSliceFirst"),
                false,
                false,
            ),
            (
                recorder,
                position,
                Some("EnableTotalsSliceLast"),
                false,
                false,
            ),
            ("Independent", "Day", filter, true, false),
            ("Independent", "Day", filter, false, true),
        ] {
            let (stand, path, mut before) = periodic_field_fixture(period, mode, flag, mixed);
            if owner_version {
                before = before.replace("2.20", "2.22");
                fs::write(&path, &before).unwrap();
            }
            let (mut client, mut args) = periodic_attribute_client(&stand, "en", minor);
            let schema = client.request("metadata/creationSchema", &args);
            let caps = &schema["capabilities"];
            assert!(caps.get("numberQualifiers").is_none());
            assert!(
                !caps["primitiveTypes"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|choice| choice["default"]["kind"] == "number")
            );
            args["request"] = json!({"owner":OWNER,"snapshot":schema["snapshot"],"kind":"attribute","name":"Amount","types":[number_type(10, 0, false)]});
            assert!(client.response("metadata/previewCreate", &args)["error"].is_object());
            assert_eq!(fs::read(&path).unwrap(), before.as_bytes());
            client.finish();
        }
    }
}

#[test]
fn periodic_attribute_numbers_reject_unverified_qualifier_combinations() {
    let (stand, path, before) = periodic_field_fixture("Second", "Independent", None, false);
    let (mut client, mut args) = periodic_attribute_client(&stand, "en", 134);
    let schema = client.request("metadata/creationSchema", &args);
    for types in [
        json!([number_type(11, 0, false)]),
        json!([number_type(10, 0, true)]),
        json!([number_type(10, 1, false)]),
        json!([number_type(5, 2, true)]),
        json!([number_type(10, 0, false), {"kind":"boolean"}]),
    ] {
        args["request"] = json!({"owner":OWNER,"snapshot":schema["snapshot"],"kind":"attribute","name":"Amount","types":types});
        assert!(client.response("metadata/previewCreate", &args)["error"].is_object());
        assert_eq!(fs::read(&path).unwrap(), before.as_bytes());
    }
    client.finish();
}

#[test]
fn periodic_characteristic_reference_attribute_replays_exact_plan_on_minors_133_and_134() {
    for minor in [133, 134] {
        for flag in [None, Some("MainFilterOnPeriod")] {
            check_periodic_reference(
                minor,
                "RecorderPosition",
                flag,
                "ChartOfCharacteristicTypes",
                flag.is_none(),
            );
        }
    }
}

#[test]
fn periodic_enum_reference_attribute_replays_exact_plan_on_minors_133_and_134() {
    for minor in [133, 134] {
        for (period, flag, supported) in [
            ("Second", None, true),
            ("Day", Some("MainFilterOnPeriod"), true),
            ("Month", Some("MainFilterOnPeriod"), true),
            ("Day", None, true),
            ("Second", Some("MainFilterOnPeriod"), false),
            ("Month", None, false),
            ("Quarter", Some("MainFilterOnPeriod"), false),
            ("Second", Some("EnableTotalsSliceFirst"), false),
            ("Second", Some("EnableTotalsSliceLast"), false),
        ] {
            check_periodic_reference(minor, period, flag, "Enum", supported);
        }
    }
}

fn check_periodic_reference(
    minor: u32,
    period: &str,
    flag: Option<&str>,
    tag: &str,
    supported: bool,
) {
    let (mode, folder, id) = match tag {
        "Enum" => ("Independent", "Enums", "enum:Kinds"),
        "ChartOfCharacteristicTypes" => (
            "RecorderSubordinate",
            "ChartsOfCharacteristicTypes",
            "chart-of-characteristic-types:Kinds",
        ),
        _ => unreachable!(),
    };
    let (stand, path, before) = periodic_field_fixture(period, mode, flag, false);
    let config = stand.0.join("src/Configuration.xml");
    fs::write(
        &config,
        fs::read_to_string(&config).unwrap().replace(
            "<InformationRegister>Codes</InformationRegister>",
            &format!("<InformationRegister>Codes</InformationRegister><{tag}>Kinds</{tag}>"),
        ),
    )
    .unwrap();
    let target = stand.0.join("src").join(folder).join("Kinds.xml");
    fs::create_dir_all(target.parent().unwrap()).unwrap();
    let original = descriptor(tag, "55555555-5555-4555-8555-555555555555", "Kinds", "", "");
    fs::write(&target, &original).unwrap();
    let (mut client, mut args) =
        periodic_attribute_client(&stand, if minor == 133 { "ru" } else { "en" }, minor);
    let schema = client.request("metadata/creationSchema", &args);
    assert_eq!(schema["kinds"], json!(["attribute"]));
    assert_eq!(schema.get("xmlContext").is_some(), minor == 134);
    let reference = schema["references"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["object"] == id);
    assert_eq!(reference.is_some(), supported);
    if let Some(reference) = reference {
        assert_eq!(reference["key"]["name"], format!("{tag}Ref.Kinds"));
    }
    let types = json!([{"kind":"reference","object":id}]);
    args["request"] = json!({"owner":OWNER,"snapshot":schema["snapshot"],"kind":"attribute","name":"Kind","types":types});
    if !supported {
        assert!(client.response("metadata/previewCreate", &args)["error"].is_object());
        assert_eq!(fs::read(&path).unwrap(), before.as_bytes());
        client.finish();
        return;
    }
    assert_eq!(schema["writable"], true);
    for composite in [
        json!([{"kind":"reference","object":id},{"kind":"reference","object":"catalog:Goods"}]),
        json!([{"kind":"reference","object":id},{"kind":"boolean"}]),
    ] {
        args["request"]["types"] = composite;
        assert!(client.response("metadata/previewCreate", &args)["error"].is_object());
        assert_eq!(fs::read(&path).unwrap(), before.as_bytes());
    }
    args["request"]["types"] = types;
    let plan = client.request("metadata/previewCreate", &args);
    let snapshots = plan["prepared"]["referenceSnapshots"].as_object().unwrap();
    assert_eq!(snapshots.len(), 1);
    assert_eq!(
        snapshots[id],
        eska_project_core::project::metadata_edit::snapshot(&original)
    );
    assert_eq!(fs::read(&path).unwrap(), before.as_bytes());
    let expected = reviewed_attribute_output(&before, &plan);
    assert!(expected.contains(&format!("<v8:Type>cfg:{tag}Ref.Kinds</v8:Type>")));
    assert!(expected.contains("<FillChecking>DontCheck</FillChecking>"));
    assert!(expected.contains("<Indexing>DontIndex</Indexing>"));
    assert_eq!(expected.matches("<v8:Type>").count(), 1);
    assert!(!expected.contains("cfg:Characteristic.") && !expected.contains("TypeSet"));
    args["prepared"] = plan["prepared"].clone();
    reject_stale_periodic_reference(&mut client, &mut args, &path, &before, &target, &original);
    let result = client.request("metadata/create", &args);
    assert_eq!(result["objectId"], format!("{OWNER}/attribute:Kind"));
    assert_eq!(result["uuid"], plan["prepared"]["identity"]["uuid"]);
    assert_eq!(
        result["snapshot"],
        plan["prepared"]["expectedOutputSnapshot"]
    );
    assert_eq!(
        result["snapshot"],
        eska_project_core::project::metadata_edit::snapshot(&expected)
    );
    assert_eq!(fs::read(&path).unwrap(), expected.as_bytes());
    assert_eq!(fs::read(&target).unwrap(), original.as_bytes());
    if tag == "Enum" && period == "Day" && flag.is_none() {
        check_new_enum_fill(&mut client, &args, &result, &path, &expected);
    }
    client.finish();
}

fn reject_stale_periodic_reference(
    client: &mut Client,
    args: &mut serde_json::Value,
    path: &std::path::Path,
    before: &str,
    target: &std::path::Path,
    original: &str,
) {
    let prepared = args["prepared"].clone();
    args["prepared"]["referenceSnapshots"] = json!({});
    assert_eq!(
        client.response("metadata/create", args)["error"]["data"]["kind"],
        "property_conflict"
    );
    args["prepared"] = prepared;
    fs::write(path, format!("{before}<!-- stale owner -->")).unwrap();
    assert_eq!(
        client.response("metadata/create", args)["error"]["data"]["kind"],
        "property_conflict"
    );
    assert_eq!(
        fs::read_to_string(path).unwrap(),
        format!("{before}<!-- stale owner -->")
    );
    fs::write(path, before).unwrap();
    fs::write(target, format!("{original}<!-- stale -->")).unwrap();
    assert_eq!(
        client.response("metadata/create", args)["error"]["data"]["kind"],
        "property_conflict"
    );
    assert_eq!(fs::read(path).unwrap(), before.as_bytes());
    fs::write(target, original).unwrap();
}

fn check_new_enum_fill(
    client: &mut Client,
    args: &serde_json::Value,
    created: &serde_json::Value,
    path: &std::path::Path,
    expected: &str,
) {
    let mut edit = json!({"sessionId":args["sessionId"],"projectId":args["projectId"],"generation":created["generation"],"objectId":created["objectId"]});
    let info = client.request("metadata/propertyEditing", &edit);
    assert_eq!(info["writable"], true);
    let field = info["fields"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["schema"]["domain"] == "FillChecking")
        .unwrap();
    assert_eq!(field["value"], "DontCheck");
    assert_eq!(field["schema"]["values"], json!(["DontCheck", "ShowError"]));
    edit["snapshot"] = created["snapshot"].clone();
    edit["path"] = field["path"].clone();
    edit["change"] = json!({"kind":"text","value":"ShowError"});
    let preview = client.request("metadata/previewProperty", &edit);
    assert_eq!(preview["valid"], true);
    assert_eq!(preview["changes"].as_array().unwrap().len(), 1);
    assert_eq!(fs::read_to_string(path).unwrap(), expected);
    let result = client.request("metadata/updateProperty", &edit);
    let updated = expected.replace(
        "<FillChecking>DontCheck</FillChecking>",
        "<FillChecking>ShowError</FillChecking>",
    );
    assert_eq!(fs::read_to_string(path).unwrap(), updated);
    assert_eq!(
        result["editing"]["snapshot"],
        eska_project_core::project::metadata_edit::snapshot(&updated)
    );
}

#[test]
fn rpc_direct_catalog_attribute_exposes_indexing_in_both_locales() {
    for locale in ["ru", "en"] {
        let stand = named_dimension_fixture();
        let path = stand.0.join("src/Catalogs/Goods.xml");
        let before = fs::read_to_string(&path).unwrap();
        let (mut client, mut args) = periodic_attribute_client(&stand, locale, 135);
        args["owner"] = json!("catalog:Goods");
        let schema = client.request("metadata/creationSchema", &args);
        args.as_object_mut().unwrap().remove("owner");
        args.as_object_mut().unwrap().remove("kind");
        args["request"] = json!({"owner":"catalog:Goods","snapshot":schema["snapshot"],
            "kind":"attribute","name":"NewReference","types":[{"kind":"reference","object":"catalog:Goods"}]});
        let plan = client.request("metadata/previewCreate", &args);
        let insertion = plan["changes"][0]["replacement"].as_str().unwrap();
        assert!(insertion.contains("<v8:Type>cfg:CatalogRef.Goods</v8:Type>"));
        assert_eq!(
            insertion.matches("<Indexing>DontIndex</Indexing>").count(),
            1
        );
        assert!(insertion.find("</FillChecking>").unwrap() < insertion.find("<Indexing>").unwrap());
        assert_eq!(fs::read_to_string(&path).unwrap(), before);
        args.as_object_mut().unwrap().remove("request");
        args["prepared"] = plan["prepared"].clone();
        let created = client.request("metadata/create", &args);
        let expected = fs::read_to_string(&path).unwrap();
        check_new_attribute_index(&mut client, &args, &created, &path, &expected, "Index");
        client.finish();
    }
}
