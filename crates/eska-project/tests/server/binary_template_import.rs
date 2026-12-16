use super::*;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use eska_project_core::project::metadata_edit::snapshot_bytes;

#[test]
fn binary_template_upload_checks_version_preview_and_exact_byte_snapshot() {
    for version in ["2.20", "2.21", "2.22"] {
        check_common_binary_template_upload(version);
    }
}

fn check_common_binary_template_upload(version: &str) {
    let dir = support::TestDir::new();
    let root = dir.0.join("binary");
    create::create(&root, &ProjectConfig::new(ProjectType::Configuration)).unwrap();
    let src = root.join("src");
    let payload = src.join("CommonTemplates/Blob/Ext/Template.bin");
    let descriptor = src.join("CommonTemplates/Blob.xml");
    fs::create_dir_all(payload.parent().unwrap()).unwrap();
    fs::write(src.join("Configuration.xml"), format!("<MetaDataObject xmlns='http://v8.1c.ru/8.3/MDClasses' version='{version}'><Configuration uuid='11111111-1111-4111-8111-111111111111'><Properties><Name>Test</Name></Properties><ChildObjects><CommonTemplate>Blob</CommonTemplate></ChildObjects></Configuration></MetaDataObject>")).unwrap();
    fs::write(&descriptor, format!("<MetaDataObject xmlns='http://v8.1c.ru/8.3/MDClasses' version='{version}'><CommonTemplate uuid='22222222-2222-4222-8222-222222222222'><Properties><Name>Blob</Name><TemplateType>BinaryData</TemplateType></Properties></CommonTemplate></MetaDataObject>")).unwrap();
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
    for version in ["2.20", "2.21", "2.22"] {
        check_binary_creation_upload(version);
    }
}

fn check_binary_creation_upload(version: &str) {
    let dir = support::TestDir::new();
    let root = dir.0.join("binary-create");
    create::create(&root, &ProjectConfig::new(ProjectType::Configuration)).unwrap();
    let src = root.join("src");
    let config = src.join("Configuration.xml");
    let bytes = b"\0opaque\xff\r\n";
    let original = format!(
        "<MetaDataObject xmlns='http://v8.1c.ru/8.3/MDClasses' version='{version}'><Configuration uuid='11111111-1111-4111-8111-111111111111'><Properties><Name>Test</Name></Properties><ChildObjects/></Configuration></MetaDataObject>"
    );
    fs::write(&config, &original).unwrap();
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
            assert_eq!(fs::read(&config).unwrap(), original.as_bytes());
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
        assert_eq!(fs::read(&config).unwrap(), original.as_bytes());
        args["outputSnapshot"] = args["digest"].clone();
        assert!(client.response("metadata/binaryTemplateImportApply", &args)["error"].is_object());
        args["outputSnapshot"] = preview["outputSnapshot"].clone();
        let applied = client.request("metadata/binaryTemplateImportApply", &args);
        assert_eq!(applied["outputSnapshot"], preview["outputSnapshot"]);
        assert_eq!(applied["objectId"], preview["objectId"]);
        assert_eq!(fs::read(&output).unwrap(), bytes);
        let descriptor = fs::read_to_string(src.join("CommonTemplates/Blob.xml")).unwrap();
        assert!(descriptor.contains(&format!("version=\"{version}\"")));
        assert!(descriptor.contains("<TemplateType>BinaryData</TemplateType>"));
        args["generation"] = applied["generation"].clone();
        assert!(client.response("metadata/binaryTemplateImportApply", &args)["error"].is_object());
        client.finish();
    }
}

#[test]
fn external_binary_replacement_is_versioned_and_never_treats_addin_as_binary_data() {
    check_external_binary(
        ProjectType::Processing,
        "ExternalDataProcessor",
        "data-processor",
        "2.20",
    );
    check_external_binary(ProjectType::Report, "ExternalReport", "report", "2.21");
    check_external_binary(
        ProjectType::Processing,
        "ExternalDataProcessor",
        "data-processor",
        "2.22",
    );
}

fn external_binary_fixture(
    root: &std::path::Path,
    project_type: ProjectType,
    tag: &str,
    version: &str,
) -> ([std::path::PathBuf; 3], String, String) {
    let source = root.join("src");
    let owner = source.join("Notice.xml");
    let descriptor = source.join("Notice/Templates/Blob.xml");
    let body = source.join("Notice/Templates/Blob/Ext/Template.bin");
    fs::create_dir_all(body.parent().unwrap()).unwrap();
    fs::write(
        root.join("eska.toml"),
        format!("[project]\ntype={:?}\n", project_type.as_str()),
    )
    .unwrap();
    let root_xml = format!(
        "<MetaDataObject xmlns='http://v8.1c.ru/8.3/MDClasses' version='{version}'><{tag} uuid='11111111-1111-4111-8111-111111111111'><Properties><Name>Notice</Name></Properties><ChildObjects><Template>Blob</Template></ChildObjects></{tag}></MetaDataObject>"
    );
    let desc_xml = format!(
        "<MetaDataObject xmlns='http://v8.1c.ru/8.3/MDClasses' version='{version}'><Template uuid='22222222-2222-4222-8222-222222222222'><Properties><Name>Blob</Name><TemplateType>BinaryData</TemplateType></Properties></Template></MetaDataObject>"
    );
    fs::write(&owner, &root_xml).unwrap();
    fs::write(&descriptor, &desc_xml).unwrap();
    fs::write(&body, b"\x00old\xff").unwrap();
    ([owner, descriptor, body], root_xml, desc_xml)
}

fn check_external_binary(project_type: ProjectType, tag: &str, id_kind: &str, version: &str) {
    let dir = support::TestDir::new();
    let root = dir.0.join("external-binary");
    let ([owner, descriptor, body], root_xml, desc_xml) =
        external_binary_fixture(&root, project_type, tag, version);
    let candidate = b"\xff\x01\x00new";
    for (minor, writable) in [(96, true), (97, false), (97, true)] {
        let mut client = Client::new(&root, "ru");
        let hello = client.request("initialize", &json!({"apiVersion":{"major":1,"minor":minor},"client":{"name":"external-binary","version":"1"},"allowPropertyEdits":writable}));
        assert_eq!(
            hello["capabilities"]["externalBinaryTemplateImport"].is_object(),
            minor == 97 && writable
        );
        let opened = client.request("workspace/open", &json!({"start":{"value":root,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false}));
        let project = &opened["projects"][0];
        let mut args = json!({"sessionId":opened["sessionId"],"projectId":project["projectId"],"generation":project["generation"],
            "objectId":format!("{id_kind}:Notice/template:Blob")});
        let read = client.response("metadata/externalBinaryTemplate", &args);
        if minor < 97 {
            assert_eq!(read["error"]["code"], -32601);
            client.finish();
            continue;
        }
        let info = &read["result"];
        assert_eq!(info["writable"], writable);
        assert_eq!(info["paths"][0]["value"], "Notice.xml");
        assert_eq!(
            info["paths"][2]["value"],
            "Notice/Templates/Blob/Ext/Template.bin"
        );
        args["snapshot"] = info["snapshot"].clone();
        args["bytes"] = json!(candidate.len());
        args["digest"] = json!(snapshot_bytes(candidate));
        if !writable {
            assert!(
                client.response("metadata/externalBinaryTemplateImportBegin", &args)["error"]
                    .is_object()
            );
            client.finish();
            continue;
        }
        let mut invalid = args.clone();
        invalid["name"] = json!("NotACreateRoute");
        assert!(
            client.response("metadata/externalBinaryTemplateImportBegin", &invalid)["error"]
                .is_object()
        );
        fs::write(&descriptor, desc_xml.replace(">BinaryData<", ">AddIn<")).unwrap();
        assert!(
            client.response("metadata/externalBinaryTemplateImportBegin", &args)["error"]
                .is_object()
        );
        fs::write(&descriptor, &desc_xml).unwrap();
        let upload = client.request("metadata/externalBinaryTemplateImportBegin", &args);
        args["uploadId"] = upload["uploadId"].clone();
        args["offset"] = json!(0);
        args["data"] = json!(STANDARD.encode(candidate));
        assert!(client.response("metadata/binaryTemplateImportChunk", &args)["error"].is_object());
        client.request("metadata/externalBinaryTemplateImportChunk", &args);
        let plan = client.request("metadata/externalBinaryTemplateImportPreview", &args);
        assert_eq!(plan["after"]["sha256"], snapshot_bytes(candidate));
        assert_eq!(
            plan["paths"],
            json!(["Notice/Templates/Blob/Ext/Template.bin"])
        );
        assert_eq!(fs::read(&body).unwrap(), b"\x00old\xff");
        args["outputSnapshot"] = plan["outputSnapshot"].clone();
        let saved = client.request("metadata/externalBinaryTemplateImportApply", &args);
        assert_eq!(saved["resultSnapshot"], plan["resultSnapshot"]);
        args["generation"] = saved["generation"].clone();
        assert!(
            client.response("metadata/externalBinaryTemplateImportApply", &args)["error"]
                .is_object()
        );
        assert_eq!(fs::read(&body).unwrap(), candidate);
        assert_eq!(fs::read_to_string(&owner).unwrap(), root_xml);
        assert_eq!(fs::read_to_string(&descriptor).unwrap(), desc_xml);
        client.finish();
    }
}
