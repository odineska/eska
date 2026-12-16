use super::*;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use eska_project_core::project::metadata_edit::snapshot_bytes;

fn fixture(
    root: &std::path::Path,
    tag: &str,
    project_type: &str,
    version: &str,
) -> [std::path::PathBuf; 4] {
    let source = root.join("src");
    let owner = source.join("Demo.xml");
    let desc = source.join("Demo/Templates/Letter.xml");
    let manifest = source.join("Demo/Templates/Letter/Ext/Template.xml");
    let page = source.join("Demo/Templates/Letter/Ext/Template/ru.html");
    fs::create_dir_all(page.parent().unwrap()).unwrap();
    fs::write(
        root.join("eska.toml"),
        format!("[project]\ntype={project_type:?}\n"),
    )
    .unwrap();
    fs::write(&owner, format!("<MetaDataObject xmlns='http://v8.1c.ru/8.3/MDClasses' version='{version}'><{tag} uuid='11111111-1111-4111-8111-111111111111'><Properties><Name>Demo</Name></Properties><ChildObjects><Template>Letter</Template></ChildObjects></{tag}></MetaDataObject>")).unwrap();
    fs::write(&desc, format!("<MetaDataObject xmlns='http://v8.1c.ru/8.3/MDClasses' version='{version}'><Template uuid='22222222-2222-4222-8222-222222222222'><Properties><Name>Letter</Name><TemplateType>HTMLDocument</TemplateType></Properties></Template></MetaDataObject>")).unwrap();
    fs::write(
        &manifest,
        "<Help xmlns='http://v8.1c.ru/8.3/xcf/extrnprops' version='2.20'><Page>ru</Page></Help>",
    )
    .unwrap();
    fs::write(&page, b"<!DOCTYPE html><p>Old</p>\n").unwrap();
    [owner, desc, manifest, page]
}

fn connect(
    root: &std::path::Path,
    id: &str,
    minor: u32,
    writable: bool,
) -> (Client, serde_json::Value) {
    let mut client = Client::new(root, "ru");
    let hello = client.request("initialize", &json!({"apiVersion":{"major":1,"minor":minor},"client":{"name":"external-html","version":"1"},"allowPropertyEdits":writable}));
    assert_eq!(
        hello["capabilities"]["externalHtmlTemplateImport"].is_object(),
        minor >= 99 && writable
    );
    assert_eq!(
        hello["capabilities"]["externalHtmlTemplateCreate"].is_object(),
        minor >= 100 && writable
    );
    assert_eq!(
        hello["capabilities"]["dataProcessorHtmlTemplateImport"].is_object(),
        minor >= 108 && writable
    );
    assert_eq!(
        hello["capabilities"]["dataProcessorHtmlTemplateCreate"].as_bool(),
        (minor >= 109 && writable).then_some(true)
    );
    let opened = client.request("workspace/open", &json!({"start":{"value":root,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false}));
    let project = &opened["projects"][0];
    let args = json!({"sessionId":opened["sessionId"],"projectId":project["projectId"],"generation":project["generation"],"objectId":id});
    (client, args)
}

#[test]
fn external_html_is_processing_220_only_and_never_uses_unregistered_pages() {
    for (tag, project_type, version, id) in [
        (
            "ExternalDataProcessor",
            "processing",
            "2.22",
            "data-processor:Demo/template:Letter",
        ),
        (
            "ExternalReport",
            "report",
            "2.20",
            "report:Demo/template:Letter",
        ),
    ] {
        let dir = support::TestDir::new();
        let root = dir.0.join("unsupported");
        let files = fixture(&root, tag, project_type, version);
        let before = files.each_ref().map(|p| fs::read(p).unwrap());
        let (mut client, mut args) = connect(&root, id, 100, true);
        args["language"] = json!("ru");
        assert!(client.response("metadata/externalHtmlTemplate", &args)["error"].is_object());
        let page = b"<p>new page</p>";
        args.as_object_mut().unwrap().remove("objectId");
        args["name"] = json!("NewLetter");
        args["externalObject"] = json!(id.split_once('/').unwrap().0);
        args["bytes"] = json!(page.len());
        args["digest"] = json!(snapshot_bytes(page));
        args["uploadId"] =
            client.request("metadata/externalHtmlTemplateCreateBegin", &args)["uploadId"].clone();
        args["offset"] = json!(0);
        args["data"] = json!(STANDARD.encode(page));
        client.request("metadata/externalHtmlTemplateCreateChunk", &args);
        assert!(
            client.response("metadata/externalHtmlTemplateCreatePreview", &args)["error"]
                .is_object()
        );
        assert!(!root.join("src/Demo/Templates/NewLetter.xml").exists());
        assert_eq!(files.each_ref().map(|p| fs::read(p).unwrap()), before);
        client.finish();
    }
}

#[test]
fn external_html_replacement_binds_declared_page_manifest_and_review() {
    let dir = support::TestDir::new();
    let root = dir.0.join("external-html");
    let files = fixture(&root, "ExternalDataProcessor", "processing", "2.20");
    let before = files.each_ref().map(|p| fs::read(p).unwrap());
    let candidate = "\u{feff}<!DOCTYPE html>\r\n<p>Пример &amp; проверка</p>".as_bytes();
    for (minor, writable) in [(98, true), (99, false), (99, true)] {
        let (mut client, mut args) = connect(
            &root,
            "data-processor:Demo/template:Letter",
            minor,
            writable,
        );
        let listed = client.response("metadata/externalHtmlTemplate", &args);
        if minor < 99 {
            assert_eq!(listed["error"]["code"], -32601);
            client.finish();
            continue;
        }
        assert_eq!(listed["result"]["languages"], json!(["ru"]));
        args["language"] = json!("../ru");
        assert!(client.response("metadata/externalHtmlTemplate", &args)["error"].is_object());
        args["language"] = json!("ru");
        let info = client.request("metadata/externalHtmlTemplate", &args);
        assert_eq!(info["writable"], writable);
        assert_eq!(info["paths"].as_array().unwrap().len(), 4);
        assert_eq!(
            info["paths"][2]["value"],
            "Demo/Templates/Letter/Ext/Template/ru.html"
        );
        args["snapshot"] = info["snapshot"].clone();
        args["bytes"] = json!(candidate.len());
        args["digest"] = json!(snapshot_bytes(candidate));
        if !writable {
            assert!(
                client.response("metadata/externalHtmlTemplateImportBegin", &args)["error"]
                    .is_object()
            );
            client.finish();
            continue;
        }
        let mut invalid = args.clone();
        invalid["name"] = json!("NotACreateRoute");
        assert!(
            client.response("metadata/externalHtmlTemplateImportBegin", &invalid)["error"]
                .is_object()
        );
        let upload = client.request("metadata/externalHtmlTemplateImportBegin", &args);
        args["uploadId"] = upload["uploadId"].clone();
        args["offset"] = json!(0);
        args["data"] = json!(STANDARD.encode(candidate));
        client.request("metadata/externalHtmlTemplateImportChunk", &args);
        let plan = client.request("metadata/externalHtmlTemplateImportPreview", &args);
        assert_eq!(plan["language"], "ru");
        assert_eq!(
            plan["paths"],
            json!(["Demo/Templates/Letter/Ext/Template/ru.html"])
        );
        assert_eq!(files.each_ref().map(|p| fs::read(p).unwrap()), before);
        args["outputSnapshot"] = plan["outputSnapshot"].clone();
        let saved = client.request("metadata/externalHtmlTemplateImportApply", &args);
        assert_eq!(saved["resultSnapshot"], plan["resultSnapshot"]);
        args["generation"] = saved["generation"].clone();
        assert!(
            client.response("metadata/externalHtmlTemplateImportApply", &args)["error"].is_object()
        );
        assert_eq!(fs::read(&files[3]).unwrap(), candidate);
        assert_eq!(
            files[..3]
                .iter()
                .map(|p| fs::read(p).unwrap())
                .collect::<Vec<_>>(),
            before[..3]
        );
        client.finish();
    }
}

#[test]
fn external_html_creation_requires_100_and_explicit_ru() {
    let dir = support::TestDir::new();
    let root = dir.0.join("external-html-create");
    let files = fixture(&root, "ExternalDataProcessor", "processing", "2.20");
    let before = files.each_ref().map(|p| fs::read(p).unwrap());
    let candidate = b"<p>new page</p>";
    for (minor, writable) in [(99, true), (100, false), (100, true)] {
        let (mut client, mut args) = connect(&root, "data-processor:Demo", minor, writable);
        args.as_object_mut().unwrap().remove("objectId");
        args["name"] = json!("NewLetter");
        args["externalObject"] = json!("data-processor:Demo");
        args["language"] = json!("ru");
        args["bytes"] = json!(candidate.len());
        args["digest"] = json!(snapshot_bytes(candidate));
        let begin = "metadata/externalHtmlTemplateCreateBegin";
        if minor < 100 || !writable {
            assert!(client.response(begin, &args)["error"].is_object());
            client.finish();
            continue;
        }
        let mut wrong = args.clone();
        wrong["language"] = json!("en");
        assert!(client.response(begin, &wrong)["error"].is_object());
        wrong["language"] = json!("ru");
        wrong["languageObject"] = json!("language:Russian");
        assert!(client.response(begin, &wrong)["error"].is_object());
        let upload = client.request(begin, &args);
        args["uploadId"] = upload["uploadId"].clone();
        args["offset"] = json!(0);
        args["data"] = json!(STANDARD.encode(candidate));
        assert!(
            client.response("metadata/externalHtmlTemplateImportChunk", &args)["error"].is_object()
        );
        client.request("metadata/externalHtmlTemplateCreateChunk", &args);
        let plan = client.request("metadata/externalHtmlTemplateCreatePreview", &args);
        assert_eq!(plan["objectId"], "data-processor:Demo/template:NewLetter");
        assert_eq!(plan["language"], "ru");
        assert_eq!(plan["paths"].as_array().unwrap().len(), 4);
        assert_eq!(files.each_ref().map(|p| fs::read(p).unwrap()), before);
        args["outputSnapshot"] = plan["outputSnapshot"].clone();
        let saved = client.request("metadata/externalHtmlTemplateCreateApply", &args);
        assert_eq!(saved["language"], "ru");
        assert_eq!(saved["objectId"], plan["objectId"]);
        let ext = root.join("src/Demo/Templates/NewLetter/Ext");
        assert_eq!(fs::read(ext.join("Template/ru.html")).unwrap(), candidate);
        assert!(
            fs::read_to_string(ext.join("Template.xml"))
                .unwrap()
                .contains("<Page>ru</Page>")
        );
        assert_eq!(
            &files.each_ref().map(|p| fs::read(p).unwrap())[1..],
            &before[1..]
        );
        client.finish();
    }
}

#[test]
fn common_html_page_add_negotiates_101_and_adds_to_the_selected_language_only() {
    for version in ["2.20", "2.21"] {
        common_html_page_add_profile(version);
    }
}

fn common_html_page_add_profile(version: &str) {
    let dir = support::TestDir::new();
    let root = dir.0.join("html-page-add");
    let source = root.join("src");
    let pages = source.join("CommonTemplates/Letter/Ext/Template");
    let manifest = pages.with_extension("xml");
    fs::create_dir_all(&pages).unwrap();
    fs::create_dir_all(source.join("Languages")).unwrap();
    fs::write(root.join("eska.toml"), "[project]\ntype='configuration'\n").unwrap();
    let config = r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses" version="2.20"><Configuration uuid="11111111-1111-4111-8111-111111111111"><Properties><Name>Demo</Name><DefaultLanguage>Language.English</DefaultLanguage></Properties><ChildObjects><Language>English</Language><Language>Russian</Language><CommonTemplate>Letter</CommonTemplate></ChildObjects></Configuration></MetaDataObject>"#;
    fs::write(
        source.join("Configuration.xml"),
        config.replace("2.20", version),
    )
    .unwrap();
    for (name, code) in [("English", "en"), ("Russian", "ru")] {
        fs::write(source.join(format!("Languages/{name}.xml")), format!(r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses" version="{version}"><Language uuid="22222222-2222-4222-8222-222222222222"><Properties><Name>{name}</Name><LanguageCode>{code}</LanguageCode></Properties></Language></MetaDataObject>"#)).unwrap();
    }
    fs::write(source.join("CommonTemplates/Letter.xml"),r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses" version="2.20"><CommonTemplate uuid="33333333-3333-4333-8333-333333333333"><Properties><Name>Letter</Name><TemplateType>HTMLDocument</TemplateType></Properties></CommonTemplate></MetaDataObject>"#.replace("2.20", version)).unwrap();
    let initial =
        r#"<Help xmlns="http://v8.1c.ru/8.3/xcf/extrnprops" version="2.20"><Page>ru</Page></Help>"#
            .replace("2.20", version);
    fs::write(&manifest, &initial).unwrap();
    fs::write(pages.join("ru.html"), b"<p>Old</p>").unwrap();
    let bytes = b"<p>New</p>";
    for (minor, writable) in [(100, true), (101, false), (101, true)] {
        let (mut client, mut args) = connect(&root, "common-template:Letter", minor, writable);
        let info = client.response("metadata/htmlPageAddInfo", &args);
        if minor < 101 {
            assert_eq!(info["error"]["code"], -32601);
            client.finish();
            continue;
        }
        assert!(info["result"].is_object(), "{info}");
        let info = &info["result"];
        assert_eq!(info["languages"].as_array().unwrap().len(), 1);
        assert_eq!(info["languages"][0]["object"], "language:English");
        args["languageObject"] = json!("language:English");
        args["language"] = json!("en");
        args["snapshot"] = info["snapshot"].clone();
        args["bytes"] = json!(bytes.len());
        args["digest"] = json!(snapshot_bytes(bytes));
        if !writable {
            assert!(client.response("metadata/htmlPageAddBegin", &args)["error"].is_object());
            client.finish();
            continue;
        }
        let mut wrong = args.clone();
        wrong["language"] = json!("ru");
        assert!(client.response("metadata/htmlPageAddBegin", &wrong)["error"].is_object());
        args["uploadId"] = client.request("metadata/htmlPageAddBegin", &args)["uploadId"].clone();
        args["offset"] = json!(0);
        args["data"] = json!(STANDARD.encode(bytes));
        assert!(client.response("metadata/htmlTemplateImportChunk", &args)["error"].is_object());
        client.request("metadata/htmlPageAddChunk", &args);
        let plan = client.request("metadata/htmlPageAddPreview", &args);
        assert_eq!(plan["language"], "en");
        assert_eq!(
            plan["paths"]
                .as_array()
                .unwrap()
                .iter()
                .map(|path| path["value"].as_str().unwrap())
                .collect::<Vec<_>>(),
            [
                "CommonTemplates/Letter/Ext/Template.xml",
                "CommonTemplates/Letter/Ext/Template/en.html"
            ]
        );
        assert_eq!(fs::read_to_string(&manifest).unwrap(), initial);
        assert!(!pages.join("en.html").exists());
        args["outputSnapshot"] = plan["outputSnapshot"].clone();
        let result = client.request("metadata/htmlPageAddApply", &args);
        assert_eq!(result["outputSnapshot"], plan["outputSnapshot"]);
        args["generation"] = result["generation"].clone();
        assert_eq!(
            fs::read_to_string(&manifest).unwrap(),
            initial.replace("</Help>", "<Page>en</Page></Help>")
        );
        assert_eq!(fs::read(pages.join("ru.html")).unwrap(), b"<p>Old</p>");
        assert_eq!(fs::read(pages.join("en.html")).unwrap(), bytes);
        args.as_object_mut().unwrap().remove("language");
        let listed = client.request("metadata/commonHtmlTemplate", &args);
        assert_eq!(listed["languages"], json!(["ru", "en"]));
        client.finish();
    }
}

#[test]
fn owned_processor_html_rpc_replaces_only_a_declared_page() {
    for version in ["2.20", "2.21"] {
        let dir = support::TestDir::new();
        let root = dir.0.join("owned-processor-html");
        let files = fixture(&root, "DataProcessor", "configuration", version);
        let source = root.join("src");
        let processors = source.join("DataProcessors");
        fs::create_dir(&processors).unwrap();
        fs::rename(source.join("Demo.xml"), processors.join("Demo.xml")).unwrap();
        fs::rename(source.join("Demo"), processors.join("Demo")).unwrap();
        let files = files.map(|file| processors.join(file.strip_prefix(&source).unwrap()));
        let config = source.join("Configuration.xml");
        fs::write(&config, format!("<MetaDataObject xmlns='http://v8.1c.ru/8.3/MDClasses' version='{version}'><Configuration uuid='33333333-3333-4333-8333-333333333333'><Properties><Name>Test</Name></Properties><ChildObjects><DataProcessor>Demo</DataProcessor></ChildObjects></Configuration></MetaDataObject>")).unwrap();
        fs::write(&files[2], format!("<Help xmlns='http://v8.1c.ru/8.3/xcf/extrnprops' version='{version}'><Page>ru</Page></Help>")).unwrap();
        let before = files.each_ref().map(|p| fs::read(p).unwrap());
        check_owned_html_rpc(&root, &files);
        assert_eq!(
            files[..3]
                .iter()
                .map(|p| fs::read(p).unwrap())
                .collect::<Vec<_>>(),
            before[..3]
        );
        check_owned_html_create_rpc(&root, version);
    }
}

fn check_owned_html_rpc(root: &std::path::Path, files: &[std::path::PathBuf; 4]) {
    const METHOD: &str = "metadata/dataProcessorHtmlTemplate";
    const CANDIDATE: &[u8] = b"<p>Changed [%1]</p>";
    let id = "data-processor:Demo/template:Letter";
    let action = |step| format!("{METHOD}Import{step}");
    let (mut client, args) = connect(root, id, 107, true);
    assert_eq!(client.response(METHOD, &args)["error"]["code"], -32601);
    client.finish();
    for writable in [false, true] {
        let (mut client, mut args) = connect(root, id, 108, writable);
        assert_eq!(client.request(METHOD, &args)["languages"], json!(["ru"]));
        args["language"] = json!("en");
        assert!(client.response(METHOD, &args)["error"].is_object());
        args["language"] = json!("ru");
        assert!(client.response("metadata/externalHtmlTemplate", &args)["error"].is_object());
        let info = client.request(METHOD, &args);
        assert_eq!(info["writable"], writable);
        assert_eq!(info["paths"].as_array().unwrap().len(), 5);
        assert_eq!(info["paths"][4]["value"], "DataProcessors/Demo.xml");
        args["snapshot"] = info["snapshot"].clone();
        args["bytes"] = json!(CANDIDATE.len());
        args["digest"] = json!(snapshot_bytes(CANDIDATE));
        if !writable {
            assert!(client.response(&action("Begin"), &args)["error"].is_object());
            client.finish();
            continue;
        }
        let mut invalid = args.clone();
        invalid["name"] = json!("Another");
        assert!(client.response(&action("Begin"), &invalid)["error"].is_object());
        args["uploadId"] = client.request(&action("Begin"), &args)["uploadId"].clone();
        args["offset"] = json!(0);
        args["data"] = json!(STANDARD.encode(CANDIDATE));
        client.request(&action("Chunk"), &args);
        let plan = client.request(&action("Preview"), &args);
        assert_eq!(
            plan["paths"],
            json!(["DataProcessors/Demo/Templates/Letter/Ext/Template/ru.html"])
        );
        assert_eq!(fs::read(&files[3]).unwrap(), b"<!DOCTYPE html><p>Old</p>\n");
        args["outputSnapshot"] = plan["outputSnapshot"].clone();
        client.request(&action("Apply"), &args);
        assert_eq!(fs::read(&files[3]).unwrap(), CANDIDATE);
        client.finish();
    }
}

fn check_owned_html_create_rpc(root: &std::path::Path, version: &str) {
    const BEGIN: &str = "metadata/dataProcessorHtmlTemplateImportBegin";
    const CANDIDATE: &[u8] = b"<p>ESKA HTML canary</p>";
    let source = root.join("src");
    let config = source.join("Configuration.xml");
    let original = fs::read_to_string(&config).unwrap();
    fs::write(
        &config,
        original.replace(
            "</ChildObjects>",
            "<Language>Russian</Language></ChildObjects>",
        ),
    )
    .unwrap();
    let language = source.join("Languages/Russian.xml");
    fs::create_dir(language.parent().unwrap()).unwrap();
    fs::write(&language, format!("<MetaDataObject xmlns='http://v8.1c.ru/8.3/MDClasses' version='{version}'><Language uuid='44444444-4444-4444-8444-444444444444'><Properties><Name>Russian</Name><LanguageCode>ru</LanguageCode></Properties></Language></MetaDataObject>")).unwrap();
    let sibling = source.join("DataProcessors/Demo/Templates/Letter/Ext/Template/ru.html");
    let sibling_before = fs::read(&sibling).unwrap();
    let owner = source.join("DataProcessors/Demo.xml");
    let before = fs::read(&owner).unwrap();
    for minor in [108, 109] {
        let (mut client, mut args) = connect(root, "data-processor:Demo", minor, true);
        args.as_object_mut().unwrap().remove("objectId");
        args["dataProcessor"] = json!("data-processor:Demo");
        args["name"] = json!("Fresh");
        args["languageObject"] = json!("language:Russian");
        args["language"] = json!("ru");
        args["bytes"] = json!(CANDIDATE.len());
        args["digest"] = json!(snapshot_bytes(CANDIDATE));
        if minor == 108 {
            assert_eq!(client.response(BEGIN, &args)["error"]["code"], -32601);
            client.finish();
            continue;
        }
        let mut wrong = args.clone();
        wrong["language"] = json!("en");
        assert!(client.response(BEGIN, &wrong)["error"].is_object());
        args["uploadId"] = client.request(BEGIN, &args)["uploadId"].clone();
        args["offset"] = json!(0);
        args["data"] = json!(STANDARD.encode(CANDIDATE));
        client.request("metadata/dataProcessorHtmlTemplateImportChunk", &args);
        let plan = client.request("metadata/dataProcessorHtmlTemplateImportPreview", &args);
        assert_eq!(plan["language"], "ru");
        assert_eq!(plan["paths"].as_array().unwrap().len(), 4);
        assert_eq!(fs::read(&owner).unwrap(), before);
        args["outputSnapshot"] = plan["outputSnapshot"].clone();
        let saved = client.request("metadata/dataProcessorHtmlTemplateImportApply", &args);
        assert_eq!(saved["objectId"], "data-processor:Demo/template:Fresh");
        assert_eq!(
            fs::read(source.join("DataProcessors/Demo/Templates/Fresh/Ext/Template/ru.html"))
                .unwrap(),
            CANDIDATE
        );
        assert_eq!(fs::read(&sibling).unwrap(), sibling_before);
        client.finish();
    }
}
