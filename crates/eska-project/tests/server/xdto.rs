use super::*;

const TARGET: &str = "XDTOPackages/Requests/Ext/Package.bin";
const CONFIG: &str = "<MetaDataObject xmlns='http://v8.1c.ru/8.3/MDClasses' version='2.22'><Configuration uuid='00000000-0000-4000-8000-000000000001'><Properties><Name>Test</Name></Properties><ChildObjects><XDTOPackage>Requests</XDTOPackage></ChildObjects></Configuration></MetaDataObject>";
const DESCRIPTOR: &str = "<MetaDataObject xmlns='http://v8.1c.ru/8.3/MDClasses' version='2.22'><XDTOPackage uuid='00000000-0000-4000-8000-000000000002'><Properties><Name>Requests</Name><Namespace>urn:requests</Namespace></Properties></XDTOPackage></MetaDataObject>";
const PAYLOAD: &str = "\u{feff}<package xmlns='http://v8.1c.ru/8.1/xdto' xmlns:xs='http://www.w3.org/2001/XMLSchema' targetNamespace='urn:requests'>\r\n <objectType name='Request'/><valueType name='Code' base='xs:string'/>\r\n</package>";

fn workspace(root: &Path) {
    create::create(root, &ProjectConfig::new(ProjectType::Configuration)).unwrap();
    let source = root.join("src");
    fs::create_dir_all(source.join(TARGET).parent().unwrap()).unwrap();
    fs::write(source.join(TARGET), PAYLOAD).unwrap();
    fs::write(source.join("Configuration.xml"), CONFIG).unwrap();
    fs::write(source.join("XDTOPackages/Requests.xml"), DESCRIPTOR).unwrap();
}

fn connect(client: &mut Client, root: &Path, minor: u32, writable: bool) -> (Value, Value) {
    let hello = client.request("initialize", &json!({"apiVersion":{"major":1,"minor":minor},"client":{"name":"xdto-test","version":"1"},"allowPropertyEdits":writable}));
    let open = client.request("workspace/open", &json!({"start":{"value":root,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false}));
    let project = &open["projects"][0];
    let input = json!({"sessionId":open["sessionId"],"projectId":project["projectId"],"generation":project["generation"],"objectId":"xdto-package:Requests"});
    (hello, input)
}

#[test]
fn xdto_ide_requires_reviewed_source_and_output_and_preserves_neighbors() {
    let fixture = support::TestDir::new();
    let root = fixture.0.join("xdto-rpc");
    workspace(&root);
    let mut client = Client::new(&root, "ru");
    let (hello, mut input) = connect(&mut client, &root, 68, true);
    assert_eq!(hello["capabilities"]["xdtoEditing"], true);
    let listing = client.request("metadata/xdtoTypes", &input);
    assert_eq!(listing["paths"][2]["value"], TARGET);
    assert_eq!(listing["writable"], true);
    input["snapshot"] = listing["snapshot"].clone();
    input["operation"] = json!({"op":"add-element","element":{"owner":"Request","name":"Note","primitive":"string","lowerBound":0,"upperBound":-1,"nillable":true}});
    let preview = client.request("metadata/previewXdtoEdit", &input);
    assert_eq!(preview["generation"], input["generation"]);
    assert_eq!(
        fs::read_to_string(root.join("src").join(TARGET)).unwrap(),
        PAYLOAD
    );
    assert!(
        preview["replacements"][0]["text"]
            .as_str()
            .unwrap()
            .contains("Note")
    );
    input["outputSnapshot"] = json!("wrong");
    assert!(client.response("metadata/applyXdtoEdit", &input)["error"].is_object());
    assert_eq!(
        fs::read_to_string(root.join("src").join(TARGET)).unwrap(),
        PAYLOAD
    );
    input["outputSnapshot"] = preview["outputSnapshot"].clone();
    let applied = client.request("metadata/applyXdtoEdit", &input);
    assert_ne!(applied["generation"], input["generation"]);
    assert_eq!(applied["outputSnapshot"], preview["outputSnapshot"]);
    assert!(client.response("metadata/applyXdtoEdit", &input)["error"].is_object());
    input["generation"] = applied["generation"].clone();
    assert!(client.response("metadata/applyXdtoEdit", &input)["error"].is_object());
    let listing = client.request("metadata/xdtoTypes", &input);
    let element = &listing["types"][0]["properties"][0];
    assert_eq!(element["name"], "Note");
    assert_eq!(element["lowerBound"], 0);
    assert_eq!(element["upperBound"], -1);
    assert_eq!(element["nillable"], true);
    assert_eq!(
        fs::read_to_string(root.join("src/Configuration.xml")).unwrap(),
        CONFIG
    );
    assert_eq!(
        fs::read_to_string(root.join("src/XDTOPackages/Requests.xml")).unwrap(),
        DESCRIPTOR
    );
    client.finish();
}

#[test]
fn xdto_ide_preserves_old_and_read_only_handshakes() {
    let fixture = support::TestDir::new();
    let root = fixture.0.join("xdto-compat");
    workspace(&root);
    for (minor, writable) in [(67, true), (68, false)] {
        let mut client = Client::new(&root, "en");
        let (hello, input) = connect(&mut client, &root, minor, writable);
        if minor == 67 {
            assert!(hello["capabilities"].get("xdtoEditing").is_none());
            assert!(client.response("metadata/xdtoTypes", &input)["error"].is_object());
        } else {
            assert_eq!(hello["capabilities"]["xdtoEditing"], false);
            let result = client.request("metadata/xdtoTypes", &input);
            assert_eq!(result["writable"], false);
            assert!(client.response("metadata/applyXdtoEdit", &input)["error"].is_object());
        }
        client.finish();
    }
}
