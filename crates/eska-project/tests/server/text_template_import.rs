use super::*;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use eska_project_core::project::metadata_edit::snapshot_bytes;

const ID: &str = "common-template:Пример";
const INITIAL: &[u8] = "\u{feff}Строка\r\nВторая\nТретья".as_bytes();

#[test]
fn text_template_import_scopes_creation_and_exact_replacement_to_one_review() {
    let dir = support::TestDir::new();
    let root = dir.0.join("template");
    create::create(&root, &ProjectConfig::new(ProjectType::Configuration)).unwrap();
    let src = root.join("src");
    fs::write(src.join("Configuration.xml"), "<MetaDataObject xmlns='http://v8.1c.ru/8.3/MDClasses' version='2.22'><Configuration uuid='11111111-1111-4111-8111-111111111111'><Properties><Name>Test</Name></Properties><ChildObjects/></Configuration></MetaDataObject>").unwrap();
    let mut client = Client::new(&root, "ru");
    let hello = client.request("initialize", &json!({"apiVersion":{"major":1,"minor":71},"client":{"name":"text-test","version":"1"},"allowPropertyEdits":true}));
    assert_eq!(
        hello["capabilities"]["textTemplateImport"]["maxBytes"],
        4_194_304
    );
    assert!(hello["capabilities"]["htmlTemplateImport"].is_null());
    let open = client.request("workspace/open", &json!({"start":{"value":root,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false}));
    let project = &open["projects"][0];
    let mut args = json!({"sessionId":open["sessionId"],"projectId":project["projectId"],"generation":project["generation"],"name":"Пример"});
    prepare(&mut client, &mut args, INITIAL);
    let preview = client.request("metadata/textTemplateImportPreview", &args);
    assert_eq!(preview["objectId"], ID);
    assert_eq!(preview["paths"].as_array().unwrap().len(), 3);
    assert_eq!(preview["after"]["bom"], true);
    let file = src.join("CommonTemplates/Пример/Ext/Template.txt");
    let descriptor = src.join("CommonTemplates/Пример.xml");
    assert!(!file.exists() && !descriptor.exists());
    let saved = apply_once(&mut client, &mut args, &preview);
    assert_eq!(saved["objectId"], ID);
    assert_eq!(fs::read(&file).unwrap(), INITIAL);
    let original = fs::read(&descriptor).unwrap();

    args.as_object_mut().unwrap().remove("name");
    args["objectId"] = json!(ID);
    let current = client.request("metadata/commonTextTemplate", &args);
    assert_eq!(current["paths"].as_array().unwrap().len(), 3);
    assert_eq!(current["text"], preview["after"]);
    args["snapshot"] = current["snapshot"].clone();
    let replacement = INITIAL.strip_prefix(b"\xef\xbb\xbf").unwrap();
    prepare(&mut client, &mut args, replacement);
    let preview = client.request("metadata/textTemplateImportPreview", &args);
    assert_eq!(preview["changed"], true);
    assert_eq!(preview["after"]["bom"], false);
    assert_eq!(
        preview["before"]["lineEndings"],
        preview["after"]["lineEndings"]
    );
    assert_eq!(fs::read(&file).unwrap(), INITIAL);

    let saved = apply_once(&mut client, &mut args, &preview);
    assert_eq!(saved["resultSnapshot"], preview["resultSnapshot"]);
    assert_eq!(fs::read(&file).unwrap(), replacement);
    assert_eq!(fs::read(&descriptor).unwrap(), original);
    let after = client.request("metadata/commonTextTemplate", &args);
    assert_eq!(after["snapshot"], saved["resultSnapshot"]);
    client.finish();
}

fn prepare(client: &mut Client, args: &mut Value, data: &[u8]) {
    args["bytes"] = json!(data.len());
    args["digest"] = json!(snapshot_bytes(data));
    args["uploadId"] = client.request("metadata/textTemplateImportBegin", args)["uploadId"].clone();
    args["offset"] = json!(0);
    args["data"] = json!(STANDARD.encode(data));
    client.request("metadata/textTemplateImportChunk", args);
}

fn apply_once(client: &mut Client, args: &mut Value, preview: &Value) -> Value {
    args["outputSnapshot"] = args["digest"].clone();
    assert!(client.response("metadata/textTemplateImportApply", args)["error"].is_object());
    args["outputSnapshot"] = preview["outputSnapshot"].clone();
    let saved = client.request("metadata/textTemplateImportApply", args);
    args["generation"] = saved["generation"].clone();
    assert!(client.response("metadata/textTemplateImportApply", args)["error"].is_object());
    saved
}
