use super::*;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use eska_project_core::project::metadata_edit::snapshot_bytes;

#[test]
fn binary_template_upload_checks_version_preview_and_exact_byte_snapshot() {
    let dir = support::TestDir::new();
    let root = dir.0.join("binary");
    create::create(&root, &ProjectConfig::new(ProjectType::Configuration)).unwrap();
    let src = root.join("src");
    let payload = src.join("CommonTemplates/Blob/Ext/Template.bin");
    let descriptor = src.join("CommonTemplates/Blob.xml");
    fs::create_dir_all(payload.parent().unwrap()).unwrap();
    fs::write(src.join("Configuration.xml"), "<MetaDataObject xmlns='http://v8.1c.ru/8.3/MDClasses' version='2.20'><Configuration uuid='11111111-1111-4111-8111-111111111111'><Properties><Name>Test</Name></Properties><ChildObjects><CommonTemplate>Blob</CommonTemplate></ChildObjects></Configuration></MetaDataObject>").unwrap();
    fs::write(&descriptor, "<MetaDataObject xmlns='http://v8.1c.ru/8.3/MDClasses' version='2.20'><CommonTemplate uuid='22222222-2222-4222-8222-222222222222'><Properties><Name>Blob</Name><TemplateType>BinaryData</TemplateType></Properties></CommonTemplate></MetaDataObject>").unwrap();
    let old_xml = fs::read(&descriptor).unwrap();
    fs::write(&payload, b"\0binary\xff").unwrap();
    let open_args = json!({"start":{"value":root,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false});
    for minor in [73, 74] {
        let mut client = Client::new(&root, "ru");
        let hello = client.request("initialize", &json!({"apiVersion":{"major":1,"minor":minor},"client":{"name":"binary-test","version":"1"},"allowPropertyEdits":true}));
        let open = client.request("workspace/open", &open_args);
        let project = &open["projects"][0];
        let mut args = json!({"sessionId":open["sessionId"],"projectId":project["projectId"],"generation":project["generation"],"objectId":"common-template:Blob"});
        if minor == 73 {
            assert!(hello["capabilities"]["binaryTemplateImport"].is_null());
            assert_eq!(
                client.response("metadata/commonBinaryTemplate", &args)["error"]["code"],
                -32601
            );
            client.finish();
            continue;
        }
        assert_eq!(
            hello["capabilities"]["binaryTemplateImport"]["maxBytes"],
            4_194_304
        );
        let owner = client.request("metadata/commonBinaryTemplate", &args);
        assert_eq!(owner["payload"]["sha256"], snapshot_bytes(b"\0binary\xff"));
        assert_eq!(owner["paths"].as_array().unwrap().len(), 3);
        // Ensure actual chunking across a request boundary without decoding the resource.
        let bytes = vec![255; 150_000];
        args["bytes"] = json!(bytes.len());
        args["digest"] = json!(snapshot_bytes(&bytes));
        args["snapshot"] = owner["snapshot"].clone();
        args["uploadId"] =
            client.request("metadata/binaryTemplateImportBegin", &args)["uploadId"].clone();
        for (index, chunk) in bytes.chunks(131_072).enumerate() {
            args["offset"] = json!(index * 131_072);
            args["data"] = json!(STANDARD.encode(chunk));
            client.request("metadata/binaryTemplateImportChunk", &args);
        }
        args["outputSnapshot"] = args["digest"].clone();
        assert!(client.response("metadata/binaryTemplateImportApply", &args)["error"].is_object());
        let preview = client.request("metadata/binaryTemplateImportPreview", &args);
        assert_eq!(preview["before"], owner["payload"]);
        assert_eq!(preview["after"]["sha256"], args["digest"]);
        assert_eq!(fs::read(&payload).unwrap(), b"\0binary\xff");
        args["outputSnapshot"] = preview["outputSnapshot"].clone();
        let applied = client.request("metadata/binaryTemplateImportApply", &args);
        assert_eq!(applied["resultSnapshot"], preview["resultSnapshot"]);
        args["generation"] = applied["generation"].clone();
        assert!(client.response("metadata/binaryTemplateImportApply", &args)["error"].is_object());
        assert_eq!(fs::read(&payload).unwrap(), bytes);
        assert_eq!(fs::read(&descriptor).unwrap(), old_xml);
        client.finish();
    }
}

#[test]
fn binary_creation_requires_api_75_and_one_reviewed_upload() {
    let dir = support::TestDir::new();
    let root = dir.0.join("binary-create");
    create::create(&root, &ProjectConfig::new(ProjectType::Configuration)).unwrap();
    let src = root.join("src");
    let config = src.join("Configuration.xml");
    let bytes = b"\0opaque\xff\r\n";
    let original = b"<MetaDataObject xmlns='http://v8.1c.ru/8.3/MDClasses' version='2.20'><Configuration uuid='11111111-1111-4111-8111-111111111111'><Properties><Name>Test</Name></Properties><ChildObjects/></Configuration></MetaDataObject>";
    fs::write(&config, original).unwrap();
    let output = src.join("CommonTemplates/Blob/Ext/Template.bin");
    for (minor, writable) in [(74, true), (75, false), (75, true)] {
        let mut client = Client::new(&root, "ru");
        let hello = client.request("initialize", &json!({"apiVersion":{"major":1,"minor":minor},"client":{"name":"binary-test","version":"1"},"allowPropertyEdits":writable}));
        assert_eq!(
            hello["capabilities"]["binaryTemplateCreate"] == true,
            minor == 75 && writable
        );
        let open = client.request("workspace/open", &json!({"start":{"value":root,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false}));
        let project = &open["projects"][0];
        let mut args = json!({"sessionId":open["sessionId"],"projectId":project["projectId"],"generation":project["generation"],"name":"Blob","digest":snapshot_bytes(bytes),"bytes":bytes.len()});
        let method = "metadata/binaryTemplateImportBegin";
        if minor < 75 || !writable {
            assert!(client.response(method, &args)["error"].is_object());
            assert_eq!(fs::read(&config).unwrap(), original);
            client.finish();
            continue;
        }
        args["uploadId"] = client.request(method, &args)["uploadId"].clone();
        args["offset"] = json!(0);
        args["data"] = json!(STANDARD.encode(bytes));
        client.request("metadata/binaryTemplateImportChunk", &args);
        let preview = client.request("metadata/binaryTemplateImportPreview", &args);
        assert_eq!(
            preview["after"],
            json!({"byteLength":bytes.len(),"sha256":snapshot_bytes(bytes)})
        );
        assert_eq!(preview["paths"].as_array().unwrap().len(), 3);
        assert!(!output.exists());
        assert_eq!(fs::read(&config).unwrap(), original);
        args["outputSnapshot"] = args["digest"].clone();
        assert!(client.response("metadata/binaryTemplateImportApply", &args)["error"].is_object());
        args["outputSnapshot"] = preview["outputSnapshot"].clone();
        let applied = client.request("metadata/binaryTemplateImportApply", &args);
        assert_eq!(applied["outputSnapshot"], preview["outputSnapshot"]);
        assert_eq!(applied["objectId"], preview["objectId"]);
        assert_eq!(fs::read(&output).unwrap(), bytes);
        args["generation"] = applied["generation"].clone();
        assert!(client.response("metadata/binaryTemplateImportApply", &args)["error"].is_object());
        client.finish();
    }
}
