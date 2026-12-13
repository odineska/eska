use super::*;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use eska_project_core::project::metadata_edit::snapshot;

const PAYLOAD: &str = "WSReferences/Example/Ext/WSDefinition.xml";
const EMPTY: &str = "<definitions xmlns='http://schemas.xmlsoap.org/wsdl/'/>";
const DESCRIPTOR: &str = "<MetaDataObject xmlns='http://v8.1c.ru/8.3/MDClasses' version='2.22'><WSReference uuid='22222222-2222-4222-8222-222222222222'><Properties><Name>Example</Name><LocationURL>https://old.invalid/description</LocationURL></Properties></WSReference></MetaDataObject>";
const OBJECT: &str = "ws-reference:Example";

fn fixture() -> (support::TestDir, std::path::PathBuf) {
    let dir = support::TestDir::new();
    let root = dir.0.join("ws");
    create::create(&root, &ProjectConfig::new(ProjectType::Configuration)).unwrap();
    let src = root.join("src");
    let payload = src.join(PAYLOAD);
    fs::create_dir_all(payload.parent().unwrap()).unwrap();
    fs::write(payload, EMPTY).unwrap();
    fs::write(src.join("Configuration.xml"), "<MetaDataObject xmlns='http://v8.1c.ru/8.3/MDClasses' version='2.22'><Configuration uuid='11111111-1111-4111-8111-111111111111'><Properties><Name>Test</Name></Properties><ChildObjects><WSReference>Example</WSReference></ChildObjects></Configuration></MetaDataObject>").unwrap();
    fs::write(src.join("WSReferences/Example.xml"), DESCRIPTOR).unwrap();
    (dir, root)
}

fn connect(client: &mut Client, root: &Path, minor: u32, writable: bool) -> (Value, Value) {
    let hello = client.request("initialize", &json!({"apiVersion":{"major":1,"minor":minor},"client":{"name":"ws-test","version":"1"},"allowPropertyEdits":writable}));
    let open = client.request("workspace/open", &json!({"start":{"value":root,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false}));
    let project = &open["projects"][0];
    let input = json!({"sessionId":open["sessionId"],"projectId":project["projectId"],"generation":project["generation"],"objectId":OBJECT});
    (hello, input)
}

fn contract() -> String {
    format!(
        "\u{feff}<?xml version='1.0' encoding='UTF-8'?><w:definitions xmlns:w='http://schemas.xmlsoap.org/wsdl/' xmlns:tns='urn:test' targetNamespace='urn:test'><w:documentation>{}</w:documentation><w:portType name='T'><w:operation name='Echo'/></w:portType><w:binding name='B' type='tns:T'><w:operation name='Echo'/></w:binding><w:service name='S'><w:port name='P' binding='tns:B'/></w:service></w:definitions>",
        "a".repeat(1_100_000)
    )
}

#[test]
fn ws_import_chunks_cross_frame_limit_and_require_review_before_one_write() {
    let (_dir, root) = fixture();
    let mut client = Client::new(&root, "ru");
    let (hello, mut input) = connect(&mut client, &root, 69, true);
    let limits = &hello["capabilities"]["wsImport"];
    assert_eq!(limits["maxBytes"], 4_194_304);
    let chunk = usize::try_from(limits["chunkBytes"].as_u64().unwrap()).unwrap();
    let listing = client.request("metadata/wsReference", &input);
    assert_eq!(listing["paths"][2]["value"], PAYLOAD);
    let content = contract();
    begin(&mut client, &mut input, &listing, &content);
    assert!(client.response("metadata/wsImportPreview", &input)["error"].is_object());
    input["outputSnapshot"] = input["digest"].clone();
    assert!(client.response("metadata/wsImportApply", &input)["error"].is_object());
    for (index, bytes) in content.as_bytes().chunks(chunk).enumerate() {
        let offset = index * chunk;
        input["offset"] = json!(offset);
        input["data"] = json!(STANDARD.encode(bytes));
        let result = client.request("metadata/wsImportChunk", &input);
        assert_eq!(result["received"], offset + bytes.len());
        assert!(client.response("metadata/wsImportChunk", &input)["error"].is_object());
    }
    let file = root.join("src").join(PAYLOAD);
    let preview = client.request("metadata/wsImportPreview", &input);
    assert_eq!(preview["addedOperations"][0]["operation"], "Echo");
    assert_eq!(preview["inputSnapshot"], input["digest"]);
    assert_ne!(preview["outputSnapshot"], input["digest"]);
    assert_eq!(fs::read_to_string(&file).unwrap(), EMPTY);
    input["outputSnapshot"] = json!("wrong");
    assert!(client.response("metadata/wsImportApply", &input)["error"].is_object());
    input["outputSnapshot"] = preview["outputSnapshot"].clone();
    let result = client.request("metadata/wsImportApply", &input);
    assert_ne!(result["generation"], input["generation"]);
    assert_eq!(fs::read_to_string(file).unwrap(), content);
    assert_eq!(
        fs::read_to_string(root.join("src/WSReferences/Example.xml")).unwrap(),
        DESCRIPTOR
    );
    input["generation"] = result["generation"].clone();
    assert!(client.response("metadata/wsImportApply", &input)["error"].is_object());
    client.finish();
}

fn begin(client: &mut Client, input: &mut Value, listing: &Value, content: &str) {
    input["bytes"] = json!(content.len());
    input["snapshot"] = listing["snapshot"].clone();
    input["digest"] = json!(snapshot(content));
    let opened = client.request("metadata/wsImportBegin", input);
    input["uploadId"] = opened["uploadId"].clone();
}

#[test]
fn ws_import_close_releases_upload_and_old_clients_do_not_get_it() {
    let (_dir, root) = fixture();
    for (minor, writable) in [(68, true), (69, false), (69, true)] {
        let mut client = Client::new(&root, "ru");
        let (hello, mut input) = connect(&mut client, &root, minor, writable);
        assert_eq!(
            hello["capabilities"]["wsImport"].is_object(),
            minor == 69 && writable
        );
        if minor < 69 {
            assert!(client.response("metadata/wsReference", &input)["error"].is_object());
        } else if !writable {
            assert_eq!(
                client.request("metadata/wsReference", &input)["writable"],
                false
            );
            assert!(client.response("metadata/wsImportBegin", &input)["error"].is_object());
        } else {
            let listing = client.request("metadata/wsReference", &input);
            begin(&mut client, &mut input, &listing, EMPTY);
            client.request("metadata/wsImportClose", &input);
            assert!(client.response("metadata/wsImportPreview", &input)["error"].is_object());
        }
        client.finish();
    }
}

#[test]
fn ws_import_refuses_a_source_changed_since_review_without_replaying() {
    let (_dir, root) = fixture();
    let mut client = Client::new(&root, "en");
    let (_, mut input) = connect(&mut client, &root, 69, true);
    let listing = client.request("metadata/wsReference", &input);
    let fresh = EMPTY.replace("/>", "><documentation>New</documentation></definitions>");
    begin(&mut client, &mut input, &listing, &fresh);
    input["offset"] = json!(0);
    input["data"] = json!(STANDARD.encode("unrelated"));
    client.request("metadata/wsImportChunk", &input);
    assert!(client.response("metadata/wsImportPreview", &input)["error"].is_object());
    begin(&mut client, &mut input, &listing, &fresh);
    input["data"] = json!(STANDARD.encode(&fresh));
    client.request("metadata/wsImportChunk", &input);
    let preview = client.request("metadata/wsImportPreview", &input);
    input["outputSnapshot"] = preview["outputSnapshot"].clone();
    let payload = root.join("src").join(PAYLOAD);
    let external = EMPTY.replace(
        "/>",
        "><documentation>External</documentation></definitions>",
    );
    fs::write(&payload, &external).unwrap();
    assert!(client.response("metadata/wsImportApply", &input)["error"].is_object());
    assert_eq!(fs::read_to_string(&payload).unwrap(), external);
    assert!(client.response("metadata/wsImportApply", &input)["error"].is_object());
    client.finish();
}
