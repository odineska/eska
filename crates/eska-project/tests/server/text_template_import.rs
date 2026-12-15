use super::*;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use eska_project_core::project::metadata_edit::snapshot_bytes;

const ID: &str = "common-template:Пример";
const INITIAL: &[u8] = "\u{feff}Строка\r\nВторая\nТретья".as_bytes();

#[test]
fn text_template_import_scopes_creation_and_exact_replacement_to_one_review() {
    for profile in ["2.20", "2.21", "2.22"] {
        check_common_text_template_import(profile);
    }
}

fn check_common_text_template_import(profile: &str) {
    let dir = support::TestDir::new();
    let root = dir.0.join("template");
    create::create(&root, &ProjectConfig::new(ProjectType::Configuration)).unwrap();
    let src = root.join("src");
    fs::write(src.join("Configuration.xml"), format!("<MetaDataObject xmlns='http://v8.1c.ru/8.3/MDClasses' version='{profile}'><Configuration uuid='11111111-1111-4111-8111-111111111111'><Properties><Name>Test</Name></Properties><ChildObjects/></Configuration></MetaDataObject>")).unwrap();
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
    let xml = std::str::from_utf8(&original).unwrap();
    assert!(xml.contains(&format!("version=\"{profile}\"")));
    assert!(xml.contains("<TemplateType>TextDocument</TemplateType>"));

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

#[test]
fn external_text_is_reviewed_exact_and_replacement_only() {
    check_external_text(
        ProjectType::Processing,
        "ExternalDataProcessor",
        "data-processor",
        "2.20",
    );
    check_external_text(ProjectType::Report, "ExternalReport", "report", "2.21");
    check_external_text(ProjectType::Report, "ExternalReport", "report", "2.22");
}

fn check_external_text(project_type: ProjectType, tag: &str, id_kind: &str, version: &str) {
    let dir = support::TestDir::new();
    let root = dir.0.join("external-text");
    let source = root.join("src");
    let owner = source.join("Notice.xml");
    let descriptor = source.join("Notice/Templates/Notes.xml");
    let body = source.join("Notice/Templates/Notes/Ext/Template.txt");
    fs::create_dir_all(body.parent().unwrap()).unwrap();
    fs::write(
        root.join("eska.toml"),
        format!("[project]\ntype={:?}\n", project_type.as_str()),
    )
    .unwrap();
    let root_xml = format!(
        "<MetaDataObject xmlns='http://v8.1c.ru/8.3/MDClasses' version='{version}'><{tag} uuid='11111111-1111-4111-8111-111111111111'><Properties><Name>Notice</Name></Properties><ChildObjects><Template>Notes</Template></ChildObjects></{tag}></MetaDataObject>"
    );
    let desc_xml = format!(
        "<MetaDataObject xmlns='http://v8.1c.ru/8.3/MDClasses' version='{version}'><Template uuid='22222222-2222-4222-8222-222222222222'><Properties><Name>Notes</Name><TemplateType>TextDocument</TemplateType></Properties></Template></MetaDataObject>"
    );
    fs::write(&owner, &root_xml).unwrap();
    fs::write(&descriptor, &desc_xml).unwrap();
    fs::write(&body, b"old\n").unwrap();
    for (minor, writable) in [(94, true), (95, false), (95, true)] {
        let mut client = Client::new(&root, "ru");
        let hello = client.request("initialize", &json!({"apiVersion":{"major":1,"minor":minor},"client":{"name":"external-text","version":"1"},"allowPropertyEdits":writable}));
        assert_eq!(
            hello["capabilities"]["externalTextTemplateImport"].is_object(),
            minor == 95 && writable
        );
        let opened = client.request("workspace/open", &json!({"start":{"value":root,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false}));
        let project = &opened["projects"][0];
        let mut args = json!({"sessionId":opened["sessionId"],"projectId":project["projectId"],"generation":project["generation"],
            "objectId":format!("{id_kind}:Notice/template:Notes")});
        let read = client.response("metadata/externalTextTemplate", &args);
        if minor < 95 {
            assert_eq!(read["error"]["code"], -32601);
            client.finish();
            continue;
        }
        let info = &read["result"];
        assert_eq!(info["writable"], writable);
        assert_eq!(info["paths"][0]["value"], "Notice.xml");
        assert_eq!(
            info["paths"][2]["value"],
            "Notice/Templates/Notes/Ext/Template.txt"
        );
        args["snapshot"] = info["snapshot"].clone();
        args["bytes"] = json!(INITIAL.len());
        args["digest"] = json!(snapshot_bytes(INITIAL));
        if !writable {
            assert!(
                client.response("metadata/externalTextTemplateImportBegin", &args)["error"]
                    .is_object()
            );
            client.finish();
            continue;
        }
        let mut invalid = args.clone();
        invalid["name"] = json!("NotACreateRoute");
        assert!(
            client.response("metadata/externalTextTemplateImportBegin", &invalid)["error"]
                .is_object()
        );
        let upload = client.request("metadata/externalTextTemplateImportBegin", &args);
        args["uploadId"] = upload["uploadId"].clone();
        args["offset"] = json!(0);
        args["data"] = json!(STANDARD.encode(INITIAL));
        assert!(client.response("metadata/textTemplateImportChunk", &args)["error"].is_object());
        client.request("metadata/externalTextTemplateImportChunk", &args);
        let plan = client.request("metadata/externalTextTemplateImportPreview", &args);
        assert_eq!(plan["after"]["bom"], true);
        assert_eq!(plan["after"]["lineEndings"]["crLf"], 1);
        assert_eq!(
            plan["paths"],
            json!(["Notice/Templates/Notes/Ext/Template.txt"])
        );
        assert_eq!(fs::read(&body).unwrap(), b"old\n");
        args["outputSnapshot"] = plan["outputSnapshot"].clone();
        let saved = client.request("metadata/externalTextTemplateImportApply", &args);
        assert_eq!(saved["resultSnapshot"], plan["resultSnapshot"]);
        args["generation"] = saved["generation"].clone();
        assert!(
            client.response("metadata/externalTextTemplateImportApply", &args)["error"].is_object()
        );
        assert_eq!(fs::read(&body).unwrap(), INITIAL);
        assert_eq!(fs::read_to_string(&owner).unwrap(), root_xml);
        assert_eq!(fs::read_to_string(&descriptor).unwrap(), desc_xml);
        client.finish();
    }
}

#[test]
fn report_resource_uploads_negotiate_minor_and_preserve_unrelated_files() {
    for version in ["2.20", "2.21"] {
        check_nested_template_upload(false, NestedOwner::Report, version);
        check_nested_template_upload(true, NestedOwner::Report, version);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum NestedOwner {
    Document,
    DataProcessor,
    Report,
}

#[test]
fn document_template_uploads_negotiate_their_minors_and_only_write_the_reviewed_payload() {
    check_nested_template_upload(false, NestedOwner::Document, "2.21");
    check_nested_template_upload(true, NestedOwner::Document, "2.21");
}

#[test]
fn processor_text_template_rpc_105_is_replacement_only_and_checks_write_permission() {
    for xml_version in ["2.20", "2.21", "2.22"] {
        check_nested_template_upload(false, NestedOwner::DataProcessor, xml_version);
    }
}

#[test]
fn processor_binary_template_rpc_107_supports_create_and_replace() {
    check_nested_template_upload(true, NestedOwner::DataProcessor, "2.20");
}

struct NestedTemplateCase {
    kind: &'static str,
    suffix: &'static str,
    method: &'static str,
    version: u32,
    original: &'static [u8],
    edited: &'static [u8],
}

const fn nested_template_case(binary: bool, owner: NestedOwner) -> NestedTemplateCase {
    if binary {
        return NestedTemplateCase {
            kind: "BinaryData",
            suffix: "bin",
            method: match owner {
                NestedOwner::Document => "documentBinaryTemplate",
                NestedOwner::DataProcessor => "dataProcessorBinaryTemplate",
                NestedOwner::Report => "reportBinaryTemplate",
            },
            version: match owner {
                NestedOwner::Document => 103,
                NestedOwner::DataProcessor => 107,
                NestedOwner::Report => 111,
            },
            original: b"\0\xffold",
            edited: b"\xff\0new",
        };
    }
    NestedTemplateCase {
        kind: "TextDocument",
        suffix: "txt",
        method: match owner {
            NestedOwner::Document => "documentTextTemplate",
            NestedOwner::DataProcessor => "dataProcessorTextTemplate",
            NestedOwner::Report => "reportTextTemplate",
        },
        version: match owner {
            NestedOwner::Document => 102,
            NestedOwner::DataProcessor => 105,
            NestedOwner::Report => 110,
        },
        original: INITIAL,
        edited: "Изменено\r\n".as_bytes(),
    }
}

const fn nested_template_owner(owner: NestedOwner) -> (&'static str, &'static str, &'static str) {
    match owner {
        NestedOwner::DataProcessor => ("DataProcessors", "DataProcessor", "data-processor"),
        NestedOwner::Document => ("Documents", "Document", "document"),
        NestedOwner::Report => ("Reports", "Report", "report"),
    }
}

fn check_nested_template_upload(binary: bool, object_owner: NestedOwner, xml_version: &str) {
    let processor = object_owner == NestedOwner::DataProcessor;
    let NestedTemplateCase {
        kind,
        suffix,
        method,
        version,
        original,
        edited,
    } = nested_template_case(binary, object_owner);
    let capability = format!("{method}Import");
    let action = |step| format!("metadata/{capability}{step}");
    let info = format!("metadata/{method}");
    let dir = support::TestDir::new();
    let root = dir.0.join("doc-text");
    create::create(&root, &ProjectConfig::new(ProjectType::Configuration)).unwrap();
    let src = root.join("src");
    let config = src.join("Configuration.xml");
    let (dir_name, owner_tag, owner_kind) = nested_template_owner(object_owner);
    let owner_path = format!("{dir_name}/Demo.xml");
    let desc_path = format!("{dir_name}/Demo/Templates/Probe.xml");
    let owner = src.join(&owner_path);
    let desc = src.join(&desc_path);
    let body_path = format!("{dir_name}/Demo/Templates/Probe/Ext/Template.{suffix}");
    let body = src.join(&body_path);
    fs::create_dir_all(body.parent().unwrap()).unwrap();
    fs::write(&config, format!("<MetaDataObject xmlns='http://v8.1c.ru/8.3/MDClasses' version='{xml_version}'><Configuration uuid='11111111-1111-4111-8111-111111111111'><Properties><Name>Test</Name></Properties><ChildObjects><{owner_tag}>Demo</{owner_tag}></ChildObjects></Configuration></MetaDataObject>")).unwrap();
    fs::write(&owner, format!("<MetaDataObject xmlns='http://v8.1c.ru/8.3/MDClasses' version='{xml_version}'><{owner_tag} uuid='22222222-2222-4222-8222-222222222222'><Properties><Name>Demo</Name></Properties><ChildObjects><Template>Probe</Template></ChildObjects></{owner_tag}></MetaDataObject>")).unwrap();
    fs::write(&desc, format!("<MetaDataObject xmlns='http://v8.1c.ru/8.3/MDClasses' version='{xml_version}'><Template uuid='33333333-3333-4333-8333-333333333333'><Properties><Name>Probe</Name><TemplateType>{kind}</TemplateType></Properties></Template></MetaDataObject>")).unwrap();
    fs::write(&body, original).unwrap();
    let originals = [&config, &owner, &desc].map(|p| fs::read(p).unwrap());
    for (minor, writable) in [(version - 1, true), (version, false), (version, true)] {
        let mut client = Client::new(&root, "ru");
        let hello = client.request("initialize", &json!({"apiVersion":{"major":1,"minor":minor},"client":{"name":"text-test","version":"1"},"allowPropertyEdits":writable}));
        assert_nested_template_capabilities(
            &hello,
            method,
            minor == version && writable,
            object_owner,
        );
        let opened = client.request("workspace/open", &json!({"start":{"value":root,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false}));
        let project = &opened["projects"][0];
        let mut args = json!({"sessionId":opened["sessionId"],"projectId":project["projectId"],"generation":project["generation"],"objectId":format!("{owner_kind}:Demo/template:Probe")});
        if minor < version {
            assert_eq!(client.response(&info, &args)["error"]["code"], -32601);
            client.finish();
            continue;
        }
        if !(processor && binary) && object_owner != NestedOwner::Report {
            assert_nested_creation_unavailable(
                &mut client,
                &args,
                &action("Begin"),
                edited,
                processor,
            );
        }
        let info = client.request(&info, &args);
        let paths: Vec<_> = info["paths"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["value"].as_str().unwrap())
            .collect();
        assert_eq!(
            paths,
            [
                "Configuration.xml",
                desc_path.as_str(),
                body_path.as_str(),
                owner_path.as_str()
            ]
        );
        args["snapshot"] = info["snapshot"].clone();
        args["bytes"] = json!(edited.len());
        args["digest"] = json!(snapshot_bytes(edited));
        if !writable {
            assert!(client.response(&action("Begin"), &args)["error"].is_object());
            client.finish();
            continue;
        }
        assert_nested_template_bad_options(&mut client, &action("Begin"), &args, processor);
        args["uploadId"] = client.request(&action("Begin"), &args)["uploadId"].clone();
        args["offset"] = json!(0);
        args["data"] = json!(STANDARD.encode(edited));
        assert!(client.response("metadata/textTemplateImportChunk", &args)["error"].is_object());
        client.request(&action("Chunk"), &args);
        let plan = client.request(&action("Preview"), &args);
        assert_eq!(plan["paths"], json!([body_path]));
        assert_eq!(fs::read(&body).unwrap(), original);
        args["outputSnapshot"] = plan["outputSnapshot"].clone();
        client.request(&action("Apply"), &args);
        assert_eq!(fs::read(&body).unwrap(), edited);
        assert_eq!(
            [&config, &owner, &desc].map(|p| fs::read(p).unwrap()),
            originals
        );
        client.finish();
    }
    check_nested_template_creation(&root, method, suffix, edited, object_owner);
}

fn assert_nested_template_capabilities(
    hello: &serde_json::Value,
    method: &str,
    writable: bool,
    object_owner: NestedOwner,
) {
    let capabilities = &hello["capabilities"];
    assert_eq!(
        capabilities[format!("{method}Import")].is_object(),
        writable
    );
    if object_owner == NestedOwner::Report {
        assert_eq!(
            capabilities[format!("{method}Create")].as_bool(),
            writable.then_some(true)
        );
    }
}

fn assert_nested_template_bad_options(
    client: &mut Client,
    method: &str,
    args: &serde_json::Value,
    replacement_only: bool,
) {
    let extra_fields: &[_] = if replacement_only {
        &[("language", "ru"), ("name", "Another")]
    } else {
        &[("language", "ru")]
    };
    for &(key, value) in extra_fields {
        let mut invalid = args.clone();
        invalid[key] = json!(value);
        assert!(client.response(method, &invalid)["error"].is_object());
    }
}

fn assert_nested_creation_unavailable(
    client: &mut Client,
    args: &serde_json::Value,
    method: &str,
    bytes: &[u8],
    processor: bool,
) {
    let mut create = json!({
        "sessionId": args["sessionId"], "projectId": args["projectId"], "generation": args["generation"],
        "name":"NewProbe", "bytes":bytes.len(), "digest":snapshot_bytes(bytes)
    });
    if processor {
        create["dataProcessor"] = json!("data-processor:Demo");
    } else {
        create["document"] = json!("document:Demo");
    }
    assert_eq!(client.response(method, &create)["error"]["code"], -32601);
}

fn check_nested_template_creation(
    root: &std::path::Path,
    method: &str,
    suffix: &str,
    bytes: &[u8],
    object_owner: NestedOwner,
) {
    let source = root.join("src");
    let (parent, directory, field, minor) = if object_owner == NestedOwner::Report {
        (
            "report:Demo",
            "Reports",
            "report",
            if suffix == "bin" { 111 } else { 110 },
        )
    } else if object_owner == NestedOwner::DataProcessor {
        (
            "data-processor:Demo",
            "DataProcessors",
            "dataProcessor",
            if suffix == "bin" { 107 } else { 106 },
        )
    } else {
        ("document:Demo", "Documents", "document", 104)
    };
    let bsl = source.join(format!("{directory}/Demo/Ext/ManagerModule.bsl"));
    fs::create_dir_all(bsl.parent().unwrap()).unwrap();
    fs::write(&bsl, b"// printing stays untouched").unwrap();
    let mut client = Client::new(root, "ru");
    let resource = format!("{method}Import");
    let hello = client.request("initialize", &json!({"apiVersion":{"major":1,"minor":minor},"client":{"name":"resource-test","version":"1"},"allowPropertyEdits":true}));
    let create = format!("{method}Create");
    assert_eq!(hello["capabilities"][&create], true);
    let opened = client.request("workspace/open", &json!({"start":{"value":root,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false}));
    let project = &opened["projects"][0];
    let mut args = json!({"sessionId":opened["sessionId"],"projectId":project["projectId"],"generation":project["generation"],
        "name":"NewProbe","bytes":bytes.len(),"digest":snapshot_bytes(bytes)});
    args[field] = json!(parent);
    let stage = |action| format!("metadata/{resource}{action}");
    if object_owner == NestedOwner::Report {
        for (field, value) in [
            ("language", json!("ru")),
            ("dataProcessor", json!("data-processor:Demo")),
            ("document", json!("document:Demo")),
        ] {
            let mut invalid = args.clone();
            invalid[field] = value;
            assert!(client.response(&stage("Begin"), &invalid)["error"].is_object());
        }
    }
    let target = format!("{directory}/Demo/Templates/NewProbe/Ext/Template.{suffix}");
    let owner = source.join(format!("{directory}/Demo.xml"));
    let original = fs::read(&owner).unwrap();
    let mut wrong = args.clone();
    wrong["name"] = json!("Probe");
    let duplicate = client.request(&stage("Begin"), &wrong);
    wrong["uploadId"] = duplicate["uploadId"].clone();
    wrong["offset"] = json!(0);
    wrong["data"] = json!(STANDARD.encode(bytes));
    client.request(&stage("Chunk"), &wrong);
    assert!(client.response(&stage("Preview"), &wrong)["error"].is_object());
    args["uploadId"] = client.request(&stage("Begin"), &args)["uploadId"].clone();
    args["offset"] = json!(0);
    args["data"] = json!(STANDARD.encode(bytes));
    client.request(&stage("Chunk"), &args);
    let plan = client.request(&stage("Preview"), &args);
    assert_eq!(plan["objectId"], format!("{parent}/template:NewProbe"));
    let mut paths: Vec<_> = plan["paths"]
        .as_array()
        .unwrap()
        .iter()
        .map(|path| path["value"].as_str().unwrap())
        .collect();
    paths.sort_unstable();
    assert_eq!(
        paths,
        [
            format!("{directory}/Demo.xml").as_str(),
            format!("{directory}/Demo/Templates/NewProbe.xml").as_str(),
            target.as_str()
        ]
    );
    assert_eq!(fs::read(&owner).unwrap(), original);
    assert!(!source.join(&target).exists());
    args["outputSnapshot"] = plan["outputSnapshot"].clone();
    let saved = client.request(&stage("Apply"), &args);
    assert_eq!(saved["objectId"], plan["objectId"]);
    assert_eq!(fs::read(source.join(target)).unwrap(), bytes);
    assert_eq!(fs::read(bsl).unwrap(), b"// printing stays untouched");
    client.finish();
}
