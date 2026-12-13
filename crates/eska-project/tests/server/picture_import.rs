use super::*;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use eska_project_core::project::metadata_edit::snapshot_bytes;

const FILE: &str = "CommonPictures/Logo/Ext/Picture/Picture.png";
const WRAPPER: &str = "CommonPictures/Logo/Ext/Picture.xml";
const ID: &str = "common-picture:Logo";
const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAABAAAAAQCAYAAAAf8/9hAAAAG0lEQVR4nGO4IK/9nxTMgA5GDRg1YJgYMAoYAGugLiDhQUo8AAAAAElFTkSuQmCC";

#[test]
fn picture_import_guards_resource_kind_and_uses_reviewed_output_instead_of_png_hash() {
    let dir = support::TestDir::new();
    let root = dir.0.join("picture");
    create::create(&root, &ProjectConfig::new(ProjectType::Configuration)).unwrap();
    let src = root.join("src");
    fs::create_dir_all(src.join("CommonPictures")).unwrap();
    fs::write(src.join("Configuration.xml"), "<MetaDataObject xmlns='http://v8.1c.ru/8.3/MDClasses' version='2.22'><Configuration uuid='11111111-1111-4111-8111-111111111111'><Properties><Name>Test</Name></Properties><ChildObjects><CommonPicture>Logo</CommonPicture></ChildObjects></Configuration></MetaDataObject>").unwrap();
    let desc = src.join("CommonPictures/Logo.xml");
    let original = "<MetaDataObject xmlns='http://v8.1c.ru/8.3/MDClasses' version='2.22'><CommonPicture uuid='22222222-2222-4222-8222-222222222222'><Properties><Name>Logo</Name></Properties></CommonPicture></MetaDataObject>";
    fs::write(&desc, original).unwrap();
    let mut client = Client::new(&root, "ru");
    let hello = client.request("initialize", &json!({"apiVersion":{"major":1,"minor":70},"client":{"name":"png-test","version":"1"},"allowPropertyEdits":true}));
    assert!(hello["capabilities"]["wsImport"].is_object());
    assert_eq!(
        hello["capabilities"]["pictureImport"]["maxBytes"],
        4_194_304
    );
    let open = client.request("workspace/open", &json!({"start":{"value":root,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false}));
    let project = &open["projects"][0];
    let mut input = json!({"sessionId":open["sessionId"],"projectId":project["projectId"],"generation":project["generation"],"objectId":ID});
    let before = client.request("metadata/commonPicture", &input);
    assert_eq!(before["png"], Value::Null);
    assert_eq!(before["paths"][2]["value"], WRAPPER);
    assert_eq!(before["paths"][3]["value"], FILE);
    let bytes = STANDARD.decode(PNG).unwrap();
    input["snapshot"] = before["snapshot"].clone();
    input["bytes"] = json!(bytes.len());
    input["digest"] = json!(snapshot_bytes(&bytes));
    input["uploadId"] = client.request("metadata/pictureImportBegin", &input)["uploadId"].clone();
    input["offset"] = json!(0);
    input["data"] = json!(PNG);
    assert!(client.response("metadata/wsImportChunk", &input)["error"].is_object());
    client.request("metadata/pictureImportChunk", &input);
    let preview = client.request("metadata/pictureImportPreview", &input);
    assert!(!src.join(FILE).exists() && !src.join(WRAPPER).exists());
    assert_eq!(preview["before"], Value::Null);
    assert_eq!(preview["after"], json!({"width":16,"height":16}));
    assert_ne!(preview["outputSnapshot"], input["digest"]);
    input["outputSnapshot"] = input["digest"].clone();
    assert!(client.response("metadata/pictureImportApply", &input)["error"].is_object());
    input["outputSnapshot"] = preview["outputSnapshot"].clone();
    let committed = client.request("metadata/pictureImportApply", &input);
    assert_eq!(fs::read(src.join(FILE)).unwrap(), bytes);
    assert!(src.join(WRAPPER).exists());
    assert_eq!(fs::read_to_string(desc).unwrap(), original);
    input["generation"] = committed["generation"].clone();
    assert!(client.response("metadata/pictureImportApply", &input)["error"].is_object());
    let after = client.request("metadata/commonPicture", &input);
    assert_eq!(after["png"], PNG);
    client.finish();
}
