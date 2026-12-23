use super::{Client, fs, json, support};

const MD: &str = "http://v8.1c.ru/8.3/MDClasses";
const OWNER: &str = "information-register:Codes";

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
            assert_eq!(
                schema["references"][0]["object"],
                "defined-type:SharedReference"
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
