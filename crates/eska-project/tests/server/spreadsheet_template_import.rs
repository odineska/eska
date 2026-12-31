use super::*;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use eska_project_core::project::metadata_edit::snapshot_bytes;

#[test]
fn spreadsheet_creation_negotiates_81_and_publishes_only_the_reviewed_exact_payload() {
    let dir = support::TestDir::new();
    let root = dir.0.join("spreadsheet-create");
    create::create(&root, &ProjectConfig::new(ProjectType::Configuration)).unwrap();
    let config = root.join("src/Configuration.xml");
    let payload = root.join("src/CommonTemplates/NewSheet/Ext/Template.xml");
    let initial=b"<MetaDataObject xmlns='http://v8.1c.ru/8.3/MDClasses' version='2.20'><Configuration uuid='11111111-1111-4111-8111-111111111111'><Properties><Name>Test</Name></Properties><ChildObjects/></Configuration></MetaDataObject>";
    let bytes = b"\xef\xbb\xbf<document xmlns='http://v8.1c.ru/8.2/data/spreadsheet'/>\r\n";
    fs::write(&config, initial).unwrap();
    for (minor, writable) in [(80, true), (81, false), (81, true)] {
        let mut client = Client::new(&root, "ru");
        let hello=client.request("initialize",&json!({"apiVersion":{"major":1,"minor":minor},"client":{"name":"schema-create-test","version":"1"},"allowPropertyEdits":writable}));
        assert_eq!(
            hello["capabilities"]["spreadsheetTemplateCreate"] == true,
            minor == 81 && writable
        );
        let open=client.request("workspace/open",&json!({"start":{"value":root,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false}));
        let project = &open["projects"][0];
        let mut args = json!({"sessionId":open["sessionId"],"projectId":project["projectId"],"generation":project["generation"],"name":"NewSheet","digest":snapshot_bytes(bytes),"bytes":bytes.len()});
        let response = client.response("metadata/spreadsheetTemplateImportBegin", &args);
        if minor < 81 || !writable {
            assert!(response["error"].is_object());
            assert!(!payload.exists());
            client.finish();
            continue;
        }
        args["uploadId"] = response["result"]["uploadId"].clone();
        args["offset"] = json!(0);
        args["data"] = json!(STANDARD.encode(bytes));
        client.request("metadata/spreadsheetTemplateImportChunk", &args);
        let plan = client.request("metadata/spreadsheetTemplateImportPreview", &args);
        assert_eq!(plan["paths"].as_array().unwrap().len(), 3);
        assert_eq!(plan["after"]["snapshot"], args["digest"]);
        assert!(!payload.exists());
        assert_eq!(fs::read(&config).unwrap(), initial);
        args["outputSnapshot"] = json!(snapshot_bytes(b"other"));
        assert!(
            client.response("metadata/spreadsheetTemplateImportApply", &args)["error"].is_object()
        );
        args["outputSnapshot"] = plan["outputSnapshot"].clone();
        let applied = client.request("metadata/spreadsheetTemplateImportApply", &args);
        assert_eq!(applied["objectId"], plan["objectId"]);
        assert_eq!(fs::read(&payload).unwrap(), bytes);
        args["generation"] = applied["generation"].clone();
        assert!(
            client.response("metadata/spreadsheetTemplateImportApply", &args)["error"].is_object()
        );
        client.finish();
    }
}

#[test]
fn spreadsheet_cell_rpc_checks_version_permission_generation_and_review() {
    check_spreadsheet_cell_rpc(None, "2.20");
    check_spreadsheet_cell_rpc(None, "2.21");
}

#[test]
fn document_spreadsheet_cell_rpc_binds_owner_and_requires_minor_87() {
    check_spreadsheet_cell_rpc(Some("Document"), "2.20");
    check_spreadsheet_cell_rpc(Some("Document"), "2.21");
}

#[test]
fn report_spreadsheet_cell_rpc_requires_minor_88() {
    check_spreadsheet_cell_rpc(Some("Report"), "2.20");
    check_spreadsheet_cell_rpc(Some("Report"), "2.21");
    check_spreadsheet_cell_rpc(Some("Report"), "2.22");
}

#[test]
fn data_processor_spreadsheet_cell_rpc_requires_minor_90() {
    check_spreadsheet_cell_rpc(Some("DataProcessor"), "2.20");
    check_spreadsheet_cell_rpc(Some("DataProcessor"), "2.21");
    check_spreadsheet_cell_rpc(Some("DataProcessor"), "2.22");
}

#[test]
fn spreadsheet_cell_rpc_allows_matching_xml_222_profiles() {
    check_spreadsheet_cell_rpc(None, "2.22");
    check_spreadsheet_cell_rpc(Some("Document"), "2.22");
}

#[test]
fn spreadsheet_cell_rpc_rejects_mixed_and_unknown_profiles() {
    let dir = support::TestDir::new();
    let root = dir.0.join("spreadsheet-mixed");
    create::create(&root, &ProjectConfig::new(ProjectType::Configuration)).unwrap();
    let (owner, payload) = cell_fixture(&root, Some("Document"), "2.22");
    let config = root.join("src/Configuration.xml");
    let descriptor = root.join("src/Documents/Notice/Templates/Sheet.xml");
    for (path, other_version) in [(&owner, "2.20"), (&descriptor, "2.20"), (&config, "2.21")] {
        let initial = fs::read_to_string(path).unwrap();
        fs::write(path, initial.replace("2.22", other_version)).unwrap();
        let mut client = Client::new(&root, "ru");
        client.request("initialize", &json!({"apiVersion":{"major":1,"minor":87},"client":{"name":"mixed","version":"1"},"allowPropertyEdits":true}));
        let open = client.request("workspace/open", &json!({"start":{"value":root,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false}));
        let project = &open["projects"][0];
        let args = json!({"sessionId":open["sessionId"],"projectId":project["projectId"],"generation":project["generation"],"objectId":"document:Notice/template:Sheet","cell":{"row":1,"column":0,"language":"ru"}});
        assert!(client.response("metadata/spreadsheetCell", &args)["error"].is_object());
        assert_eq!(fs::read_to_string(&payload).unwrap(), CELL_BODY);
        client.finish();
        fs::write(path, initial).unwrap();
    }
}

const CELL_OWNER_XML: &str = "<MetaDataObject xmlns='http://v8.1c.ru/8.3/MDClasses' version='2.20'><Document uuid='33333333-3333-4333-8333-333333333333'><Properties><Name>Notice</Name></Properties><ChildObjects><Template>Sheet</Template></ChildObjects></Document></MetaDataObject>";
const CELL_BODY: &str = "<document xmlns='http://v8.1c.ru/8.2/data/spreadsheet' xmlns:v8='http://v8.1c.ru/8.1/data/core'><rowsItem><index>1</index><row><c><c><tl><v8:item><v8:lang>ru</v8:lang><v8:content>До</v8:content></v8:item></tl></c></c></row></rowsItem></document>";

fn cell_fixture(
    root: &std::path::Path,
    kind: Option<&str>,
    version: &str,
) -> (std::path::PathBuf, std::path::PathBuf) {
    let config = root.join("src/Configuration.xml");
    let nested = kind.is_some();
    let folder = kind.map_or_else(
        || "CommonTemplates".to_owned(),
        |kind| format!("{kind}s/Notice/Templates"),
    );
    let descriptor = root.join(format!("src/{folder}/Sheet.xml"));
    let payload = root.join(format!("src/{folder}/Sheet/Ext/Template.xml"));
    let owner = root.join(format!("src/{}s/Notice.xml", kind.unwrap_or("Document")));
    let root_xml = "<MetaDataObject xmlns='http://v8.1c.ru/8.3/MDClasses' version='2.20'><Configuration uuid='11111111-1111-4111-8111-111111111111'><Properties><Name>Test</Name></Properties><ChildObjects><CommonTemplate>Sheet</CommonTemplate></ChildObjects></Configuration></MetaDataObject>";
    let descriptor_xml = "<MetaDataObject xmlns='http://v8.1c.ru/8.3/MDClasses' version='2.20'><CommonTemplate uuid='22222222-2222-4222-8222-222222222222'><Properties><Name>Sheet</Name><TemplateType>SpreadsheetDocument</TemplateType></Properties></CommonTemplate></MetaDataObject>";
    fs::create_dir_all(payload.parent().unwrap()).unwrap();
    if let Some(kind) = kind {
        fs::write(
            &owner,
            CELL_OWNER_XML
                .replace("2.20", version)
                .replace("Document", kind),
        )
        .unwrap();
    }
    let root_xml = kind.map_or_else(
        || root_xml.to_owned(),
        |kind| {
            root_xml.replace(
                "<CommonTemplate>Sheet</CommonTemplate>",
                &format!("<{kind}>Notice</{kind}>"),
            )
        },
    );
    let descriptor_xml = if nested {
        descriptor_xml.replace("CommonTemplate", "Template")
    } else {
        descriptor_xml.to_owned()
    };
    fs::write(&config, root_xml.replace("2.20", version)).unwrap();
    fs::write(&descriptor, descriptor_xml.replace("2.20", version)).unwrap();
    fs::write(&payload, CELL_BODY).unwrap();
    (owner, payload)
}

fn check_spreadsheet_cell_rpc(kind: Option<&str>, version: &str) {
    let dir = support::TestDir::new();
    let root = dir.0.join("spreadsheet-cell");
    create::create(&root, &ProjectConfig::new(ProjectType::Configuration)).unwrap();
    let (owner, payload) = cell_fixture(&root, kind, version);
    let body = CELL_BODY;
    let nested = kind.is_some();
    let (object_id, read_minor, list_minor) = match kind {
        Some("DataProcessor") => ("data-processor:Notice/template:Sheet", 90, 90),
        Some("Report") => ("report:Notice/template:Sheet", 88, 88),
        Some("Document") => ("document:Notice/template:Sheet", 87, 87),
        None => ("common-template:Sheet", 82, 83),
        _ => unreachable!("not a test schema"),
    };
    let versions = [
        (list_minor - 2, true),
        (list_minor - 1, true),
        (list_minor, false),
        (list_minor, true),
    ];
    for (minor, writable) in versions {
        fs::write(&payload, body).unwrap();
        let mut client = Client::new(&root, "ru");
        let hello=client.request("initialize",&json!({"apiVersion":{"major":1,"minor":minor},"client":{"name":"cell","version":"1"},"allowPropertyEdits":writable}));
        assert_eq!(
            hello["capabilities"]["spreadsheetCellEditing"] == true,
            minor >= 82 && writable
        );
        assert_eq!(
            hello["capabilities"]["documentSpreadsheetCellEditing"] == true,
            minor >= 87 && writable
        );
        assert_eq!(
            hello["capabilities"]["reportSpreadsheetCellEditing"] == true,
            minor >= 88 && writable
        );
        assert_eq!(
            hello["capabilities"]["dataProcessorSpreadsheetCellEditing"] == true,
            minor >= 90 && writable
        );
        let open=client.request("workspace/open",&json!({"start":{"value":root,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false}));
        let project = &open["projects"][0];
        let mut args = json!({"sessionId":open["sessionId"],"projectId":project["projectId"],"generation":project["generation"],"objectId":object_id,"cell":{"row":1,"column":0,"language":"ru"}});
        assert_cell_listing(&mut client, &args, &hello, minor, list_minor, writable);
        if minor < read_minor {
            assert_eq!(
                client.response("metadata/spreadsheetCell", &args)["error"]["code"],
                -32601
            );
            client.finish();
            continue;
        }
        let current = client.request("metadata/spreadsheetCell", &args);
        assert_eq!(current["writable"], writable);
        assert_eq!(current["text"], "До");
        assert_eq!(
            current["paths"].as_array().unwrap().len(),
            if nested { 4 } else { 3 }
        );
        if nested {
            assert!(
                current["paths"][3]["value"]
                    .as_str()
                    .unwrap()
                    .ends_with("Notice.xml")
            );
        }
        args["snapshot"] = current["snapshot"].clone();
        args["text"] = json!("После");
        if !writable {
            assert!(client.response("metadata/spreadsheetCellApply", &args)["error"].is_object());
            assert_eq!(fs::read_to_string(&payload).unwrap(), body);
            client.finish();
            continue;
        }
        let plan = client.request("metadata/spreadsheetCellPreview", &args);
        assert_eq!(plan["before"], "До");
        assert_eq!(plan["after"], "После");
        assert_eq!(fs::read_to_string(&payload).unwrap(), body);
        args["outputSnapshot"] = json!(snapshot_bytes(b"wrong"));
        assert!(client.response("metadata/spreadsheetCellApply", &args)["error"].is_object());
        args["outputSnapshot"] = plan["outputSnapshot"].clone();
        if nested {
            assert_stale_cell_owner(&mut client, &args, &owner, &payload);
        }
        let result = client.request("metadata/spreadsheetCellApply", &args);
        assert_eq!(result["resultSnapshot"], plan["resultSnapshot"]);
        assert_ne!(result["generation"], args["generation"]);
        assert!(client.response("metadata/spreadsheetCellApply", &args)["error"].is_object());
        assert_eq!(
            fs::read_to_string(&payload).unwrap(),
            body.replace("До", "После")
        );
        client.finish();
    }
}

fn assert_cell_listing(
    client: &mut Client,
    args: &Value,
    hello: &Value,
    minor: u32,
    required: u32,
    writable: bool,
) {
    let mut list = args.clone();
    list.as_object_mut().unwrap().remove("cell");
    assert_eq!(
        hello["capabilities"]["spreadsheetCells"] == true,
        minor >= 83 && writable
    );
    if minor < required {
        assert_eq!(
            client.response("metadata/spreadsheetCells", &list)["error"]["code"],
            -32601
        );
    } else {
        let page = client.request("metadata/spreadsheetCells", &list);
        assert_eq!(page["writable"], writable);
        assert_eq!(
            page["items"],
            json!([{"address":args["cell"],"excerpt":"До"}])
        );
        assert!(page["next"].is_null());
    }
}

fn assert_stale_cell_owner(
    client: &mut Client,
    args: &Value,
    owner: &std::path::Path,
    payload: &std::path::Path,
) {
    let initial = fs::read_to_string(owner).unwrap();
    fs::write(owner, format!("{initial}\n")).unwrap();
    assert!(client.response("metadata/spreadsheetCellApply", args)["error"].is_object());
    assert_eq!(fs::read_to_string(payload).unwrap(), CELL_BODY);
    fs::write(owner, initial).unwrap();
}

#[test]
fn document_spreadsheet_import_binds_document_registration_and_writes_only_body() {
    check_nested_spreadsheet_import("Document", 84);
}

#[test]
fn report_spreadsheet_import_binds_report_registration_and_writes_only_body() {
    check_nested_spreadsheet_import("Report", 89);
}

#[test]
fn data_processor_spreadsheet_import_checks_api_and_preserves_owner() {
    check_nested_spreadsheet_import("DataProcessor", 91);
}

fn owner_field(kind: &str) -> &str {
    match kind {
        "Document" => "document",
        "Report" => "report",
        "DataProcessor" => "dataProcessor",
        _ => unreachable!("not a test owner"),
    }
}

fn owner_id_kind(kind: &str) -> &str {
    if kind == "DataProcessor" {
        "data-processor"
    } else {
        owner_field(kind)
    }
}

fn check_nested_spreadsheet_import(kind: &str, required: u32) {
    let owner_kind = owner_field(kind);
    let id_kind = owner_id_kind(kind);
    let prefix = format!("metadata/{owner_kind}SpreadsheetTemplateImport");
    let dir = support::TestDir::new();
    let root = dir.0.join("nested-spreadsheet");
    create::create(&root, &ProjectConfig::new(ProjectType::Configuration)).unwrap();
    let config = root.join("src/Configuration.xml");
    let owner = root.join(format!("src/{kind}s/Notice.xml"));
    let descriptor = root.join(format!("src/{kind}s/Notice/Templates/Letter.xml"));
    let payload = root.join(format!(
        "src/{kind}s/Notice/Templates/Letter/Ext/Template.xml"
    ));
    let config_xml = "<MetaDataObject xmlns='http://v8.1c.ru/8.3/MDClasses' version='2.20'><Configuration uuid='11111111-1111-4111-8111-111111111111'><Properties><Name>Test</Name></Properties><ChildObjects><Document>Notice</Document></ChildObjects></Configuration></MetaDataObject>".replace("Document", kind).into_bytes();
    let doc_xml = "<MetaDataObject xmlns='http://v8.1c.ru/8.3/MDClasses' version='2.20'><Document uuid='22222222-2222-4222-8222-222222222222'><Properties><Name>Notice</Name></Properties><ChildObjects><Template>Letter</Template></ChildObjects></Document></MetaDataObject>".replace("Document", kind).into_bytes();
    let template_xml = b"<MetaDataObject xmlns='http://v8.1c.ru/8.3/MDClasses' version='2.20'><Template uuid='33333333-3333-4333-8333-333333333333'><Properties><Name>Letter</Name><TemplateType>SpreadsheetDocument</TemplateType></Properties></Template></MetaDataObject>";
    let old = b"<document xmlns='http://v8.1c.ru/8.2/data/spreadsheet'/>";
    let updated = b"\xef\xbb\xbf<document xmlns='http://v8.1c.ru/8.2/data/spreadsheet'/>\r\n";
    fs::create_dir_all(payload.parent().unwrap()).unwrap();
    for (path, bytes) in [
        (&config, config_xml.as_slice()),
        (&owner, doc_xml.as_slice()),
        (&descriptor, template_xml.as_slice()),
        (&payload, old.as_slice()),
    ] {
        fs::write(path, bytes).unwrap();
    }
    for (minor, writable) in [(required - 1, true), (required, false), (required, true)] {
        let mut client = Client::new(&root, "ru");
        let hello = client.request("initialize", &json!({"apiVersion":{"major":1,"minor":minor},"client":{"name":"document-spreadsheet","version":"1"},"allowPropertyEdits":writable}));
        assert_eq!(
            hello["capabilities"][format!("{owner_kind}SpreadsheetTemplateImport")].is_object(),
            minor == required && writable
        );
        let open = client.request("workspace/open", &json!({"start":{"value":root,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false}));
        let project = &open["projects"][0];
        let mut args = json!({"sessionId":open["sessionId"],"projectId":project["projectId"],"generation":project["generation"],"objectId":format!("{id_kind}:Notice/template:Letter")});
        let read = client.response(&format!("metadata/{owner_kind}SpreadsheetTemplate"), &args);
        if minor < required {
            assert_eq!(read["error"]["code"], -32601);
            client.finish();
            continue;
        }
        let info = &read["result"];
        assert_eq!(info["writable"], writable);
        assert_eq!(info["paths"][3]["value"], format!("{kind}s/Notice.xml"));
        assert!(client.response("metadata/commonSpreadsheetTemplate", &args)["error"].is_object());
        args["snapshot"] = info["snapshot"].clone();
        args["bytes"] = json!(updated.len());
        args["digest"] = json!(snapshot_bytes(updated));
        let begin = client.response(&format!("{prefix}Begin"), &args);
        if !writable {
            assert!(begin["error"].is_object());
            client.finish();
            continue;
        }
        args["uploadId"] = begin["result"]["uploadId"].clone();
        args["offset"] = json!(0);
        args["data"] = json!(STANDARD.encode(updated));
        assert!(
            client.response("metadata/spreadsheetTemplateImportChunk", &args)["error"].is_object()
        );
        client.request(&format!("{prefix}Chunk"), &args);
        let plan = client.request(&format!("{prefix}Preview"), &args);
        assert_eq!(
            plan["paths"][0],
            format!("{kind}s/Notice/Templates/Letter/Ext/Template.xml")
        );
        assert_eq!(plan["paths"].as_array().unwrap().len(), 1);
        assert_eq!(fs::read(&payload).unwrap(), old);
        args["outputSnapshot"] = plan["outputSnapshot"].clone();
        fs::write(&owner, [doc_xml.as_slice(), b"\n"].concat()).unwrap();
        assert!(client.response(&format!("{prefix}Apply"), &args)["error"].is_object());
        assert_eq!(fs::read(&payload).unwrap(), old);
        fs::write(&owner, &doc_xml).unwrap();
        // Open a fresh upload after the stale attempt so the server never retries a write.
        let new = client.request(&format!("{prefix}Begin"), &args);
        args["uploadId"] = new["uploadId"].clone();
        client.request(&format!("{prefix}Chunk"), &args);
        let plan = client.request(&format!("{prefix}Preview"), &args);
        args["outputSnapshot"] = plan["outputSnapshot"].clone();
        let result = client.request(&format!("{prefix}Apply"), &args);
        assert_eq!(result["outputSnapshot"], plan["outputSnapshot"]);
        args["generation"] = result["generation"].clone();
        assert!(client.response(&format!("{prefix}Apply"), &args)["error"].is_object());
        assert_eq!(fs::read(&payload).unwrap(), updated);
        for (path, bytes) in [
            (&config, config_xml.as_slice()),
            (&owner, doc_xml.as_slice()),
            (&descriptor, template_xml.as_slice()),
        ] {
            assert_eq!(fs::read(path).unwrap(), bytes);
        }
        client.finish();
    }
}

#[test]
fn document_spreadsheet_creation_is_opt_in_and_does_not_change_module() {
    check_nested_creation("2.20", "Document", 85);
    check_nested_creation("2.21", "Document", 85);
    check_nested_creation("2.22", "Document", 85);
}

#[test]
fn report_spreadsheet_creation_is_opt_in_and_does_not_assign_a_main_schema() {
    check_nested_creation("2.20", "Report", 89);
    check_nested_creation("2.21", "Report", 89);
    check_nested_creation("2.22", "Report", 89);
}

#[test]
fn data_processor_spreadsheet_creation_is_opt_in_for_supported_xml_profiles() {
    check_nested_creation("2.20", "DataProcessor", 91);
    check_nested_creation("2.21", "DataProcessor", 91);
    check_nested_creation("2.22", "DataProcessor", 91);
}

fn check_nested_creation(version: &str, kind: &str, required: u32) {
    let owner_kind = owner_field(kind);
    let id_kind = owner_id_kind(kind);
    let capability = match kind {
        "Report" => "reportSpreadsheetTemplateImport",
        "DataProcessor" => "dataProcessorSpreadsheetTemplateImport",
        _ => "documentSpreadsheetTemplateCreate",
    };
    let dir = support::TestDir::new();
    let root = dir.0.join("create-document-spreadsheet");
    create::create(&root, &ProjectConfig::new(ProjectType::Configuration)).unwrap();
    let config = root.join("src/Configuration.xml");
    let owner = root.join(format!("src/{kind}s/Notice.xml"));
    let body = root.join(format!(
        "src/{kind}s/Notice/Templates/NewSheet/Ext/Template.xml"
    ));
    let module = root.join(format!("src/{kind}s/Notice/Ext/ManagerModule.bsl"));
    let config_xml = "<MetaDataObject xmlns='http://v8.1c.ru/8.3/MDClasses' version='2.20'><Configuration uuid='11111111-1111-4111-8111-111111111111'><Properties><Name>Test</Name></Properties><ChildObjects><Document>Notice</Document></ChildObjects></Configuration></MetaDataObject>".replace("2.20", version).replace("Document", kind);
    let doc_xml = "<MetaDataObject xmlns='http://v8.1c.ru/8.3/MDClasses' version='2.20'><Document uuid='22222222-2222-4222-8222-222222222222'><Properties><Name>Notice</Name></Properties><ChildObjects/></Document></MetaDataObject>".replace("2.20", version).replace("Document", kind);
    let doc_xml = if kind == "Report" {
        doc_xml.replace("</Properties>", "<MainDataCompositionSchema/></Properties>")
    } else {
        doc_xml
    };
    let xml = b"\xef\xbb\xbf<document xmlns='http://v8.1c.ru/8.2/data/spreadsheet'/>\r\n";
    fs::create_dir_all(module.parent().unwrap()).unwrap();
    fs::write(&config, &config_xml).unwrap();
    fs::write(&owner, &doc_xml).unwrap();
    fs::write(&module, b"// untouched\n").unwrap();
    let prefix = format!("metadata/{owner_kind}SpreadsheetTemplateImport");
    for (minor, writable) in [(required - 1, true), (required, false), (required, true)] {
        let mut client = Client::new(&root, "ru");
        let hello = client.request("initialize", &json!({"apiVersion":{"major":1,"minor":minor},"client":{"name":"document-spreadsheet-create","version":"1"},"allowPropertyEdits":writable}));
        assert_eq!(
            hello["capabilities"].get(capability).is_some(),
            minor == required && writable
        );
        let opened = client.request("workspace/open", &json!({"start":{"value":root,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false}));
        let project = &opened["projects"][0];
        let mut args = json!({"sessionId":opened["sessionId"],"projectId":project["projectId"],"generation":project["generation"],
            "name":"NewSheet","digest":snapshot_bytes(xml),"bytes":xml.len()});
        args[owner_kind] = json!(format!("{id_kind}:Notice"));
        let begin = client.response(&format!("{prefix}Begin"), &args);
        assert!(!body.exists());
        if minor < required || !writable {
            assert!(begin["error"].is_object());
            client.finish();
            continue;
        }
        args["uploadId"] = begin["result"]["uploadId"].clone();
        args["offset"] = json!(0);
        args["data"] = json!(STANDARD.encode(xml));
        client.request(&format!("{prefix}Chunk"), &args);
        let mixed = if version == "2.20" { "2.22" } else { "2.20" };
        fs::write(&owner, doc_xml.replace(version, mixed)).unwrap();
        assert_eq!(
            client.response(&format!("{prefix}Preview"), &args)["error"]["data"]["details"]["reason"],
            "unsupported_version"
        );
        assert!(!body.exists());
        fs::write(&owner, &doc_xml).unwrap();
        let plan = client.request(&format!("{prefix}Preview"), &args);
        assert_eq!(
            plan["objectId"],
            format!("{id_kind}:Notice/template:NewSheet")
        );
        assert_eq!(plan["paths"].as_array().unwrap().len(), 3);
        assert_eq!(plan["after"]["snapshot"], args["digest"]);
        for expected in [
            "Configuration.xml".to_owned(),
            format!("{kind}s/Notice.xml"),
        ] {
            assert!(
                plan["inputs"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|path| path["value"] == expected)
            );
        }
        assert!(!body.exists());
        args["outputSnapshot"] = json!(snapshot_bytes(b"wrong"));
        assert!(client.response(&format!("{prefix}Apply"), &args)["error"].is_object());
        args["outputSnapshot"] = plan["outputSnapshot"].clone();
        client.request(&format!("{prefix}Apply"), &args);
        assert_eq!(fs::read(&body).unwrap(), xml);
        let created =
            fs::read_to_string(root.join(format!("src/{kind}s/Notice/Templates/NewSheet.xml")))
                .unwrap();
        assert!(created.contains(&format!("version=\"{version}\">")));
        assert!(created.contains("<Template uuid=\""));
        assert!(!created.contains("22222222-2222-4222-8222-222222222222"));
        assert_eq!(fs::read_to_string(&config).unwrap(), config_xml);
        assert_eq!(fs::read(&module).unwrap(), b"// untouched\n");
        let owner_after = fs::read_to_string(&owner).unwrap();
        assert!(owner_after.contains("<Template>NewSheet</Template>"));
        if kind == "Report" {
            assert!(owner_after.contains("<MainDataCompositionSchema/>"));
        }
        client.finish();
    }
}

#[test]
fn external_spreadsheet_rpc_binds_standalone_root_and_write_permission() {
    check_external_cells(
        ProjectType::Processing,
        "ExternalDataProcessor",
        "data-processor",
        "2.20",
    );
    check_external_cells(ProjectType::Report, "ExternalReport", "report", "2.21");
    check_external_cells(ProjectType::Report, "ExternalReport", "report", "2.22");
}

fn external_sheet_fixture(
    root: &std::path::Path,
    project_type: ProjectType,
    tag: &str,
    version: &str,
) -> [std::path::PathBuf; 3] {
    let source = root.join("src");
    let owner = source.join("Notice.xml");
    let template = source.join("Notice/Templates/Layout.xml");
    let body = source.join("Notice/Templates/Layout/Ext/Template.xml");
    fs::create_dir_all(body.parent().unwrap()).unwrap();
    fs::write(
        root.join("eska.toml"),
        format!("[project]\ntype = {:?}\n", project_type.as_str()),
    )
    .unwrap();
    let owner_xml = format!(
        "<MetaDataObject xmlns='http://v8.1c.ru/8.3/MDClasses' version='{version}'><{tag} uuid='11111111-1111-4111-8111-111111111111'><Properties><Name>Notice</Name></Properties><ChildObjects><Template>Layout</Template></ChildObjects></{tag}></MetaDataObject>"
    );
    let template_xml = format!(
        "<MetaDataObject xmlns='http://v8.1c.ru/8.3/MDClasses' version='{version}'><Template uuid='22222222-2222-4222-8222-222222222222'><Properties><Name>Layout</Name><TemplateType>SpreadsheetDocument</TemplateType></Properties></Template></MetaDataObject>"
    );
    fs::write(&owner, &owner_xml).unwrap();
    fs::write(&template, &template_xml).unwrap();
    fs::write(&body, CELL_BODY).unwrap();
    [owner, template, body]
}

fn check_external_cells(project_type: ProjectType, tag: &str, id_kind: &str, version: &str) {
    let dir = support::TestDir::new();
    let root = dir.0.join("external-sheet");
    let [owner, template, body] = external_sheet_fixture(&root, project_type, tag, version);
    let owner_xml = fs::read_to_string(&owner).unwrap();
    let template_xml = fs::read_to_string(&template).unwrap();
    for (minor, writable) in [(91, true), (92, false), (92, true)] {
        let mut client = Client::new(&root, "ru");
        let hello = client.request("initialize", &json!({"apiVersion":{"major":1,"minor":minor},"client":{"name":"external-spreadsheet","version":"1"},"allowPropertyEdits":writable}));
        assert_eq!(
            hello["capabilities"]["externalSpreadsheetCellEditing"] == true,
            minor == 92 && writable
        );
        let opened = client.request("workspace/open", &json!({"start":{"value":root,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false}));
        let project = &opened["projects"][0];
        let mut args = json!({"sessionId":opened["sessionId"],"projectId":project["projectId"],"generation":project["generation"],
            "objectId":format!("{id_kind}:Notice/template:Layout")});
        let list = client.response("metadata/externalSpreadsheetCells", &args);
        if minor < 92 {
            assert_eq!(list["error"]["code"], -32601);
            client.finish();
            continue;
        }
        assert_eq!(list["result"]["writable"], writable);
        args["cell"] = json!({"row":1,"column":0,"language":"ru"});
        assert!(client.response("metadata/spreadsheetCell", &args)["error"].is_object());
        let cell = client.request("metadata/externalSpreadsheetCell", &args);
        assert_eq!(cell["writable"], writable);
        assert_eq!(cell["paths"].as_array().unwrap().len(), 3);
        assert_eq!(cell["paths"][0]["value"], "Notice.xml");
        assert_eq!(
            cell["paths"][2]["value"],
            "Notice/Templates/Layout/Ext/Template.xml"
        );
        args["snapshot"] = cell["snapshot"].clone();
        args["text"] = json!("После");
        if !writable {
            assert!(
                client.response("metadata/externalSpreadsheetCellApply", &args)["error"]
                    .is_object()
            );
            assert_eq!(fs::read_to_string(&body).unwrap(), CELL_BODY);
            client.finish();
            continue;
        }
        let review = client.request("metadata/externalSpreadsheetCellPreview", &args);
        args["outputSnapshot"] = review["outputSnapshot"].clone();
        assert!(client.response("metadata/spreadsheetCellApply", &args)["error"].is_object());
        fs::write(&owner, format!("{owner_xml}\n")).unwrap();
        assert!(
            client.response("metadata/externalSpreadsheetCellApply", &args)["error"].is_object()
        );
        assert_eq!(fs::read_to_string(&body).unwrap(), CELL_BODY);
        fs::write(&owner, &owner_xml).unwrap();
        let applied = client.request("metadata/externalSpreadsheetCellApply", &args);
        assert_eq!(applied["resultSnapshot"], review["resultSnapshot"]);
        args["generation"] = applied["generation"].clone();
        assert!(
            client.response("metadata/externalSpreadsheetCellApply", &args)["error"].is_object()
        );
        assert_eq!(
            fs::read_to_string(&body).unwrap(),
            CELL_BODY.replace("До", "После")
        );
        assert_eq!(fs::read_to_string(&owner).unwrap(), owner_xml);
        assert_eq!(fs::read_to_string(&template).unwrap(), template_xml);
        client.finish();
    }
}

#[test]
fn external_spreadsheet_replacement_is_opt_in_and_only_writes_reviewed_body() {
    check_external_replacement(
        ProjectType::Processing,
        "ExternalDataProcessor",
        "data-processor",
        "2.20",
    );
    check_external_replacement(ProjectType::Report, "ExternalReport", "report", "2.21");
    check_external_replacement(ProjectType::Report, "ExternalReport", "report", "2.22");
}

fn check_external_replacement(project_type: ProjectType, tag: &str, id_kind: &str, version: &str) {
    let dir = support::TestDir::new();
    let root = dir.0.join("replace-external-sheet");
    let [owner, template, body] = external_sheet_fixture(&root, project_type, tag, version);
    let owner_xml = fs::read_to_string(&owner).unwrap();
    let template_xml = fs::read_to_string(&template).unwrap();
    let updated = b"\xef\xbb\xbf<document xmlns='http://v8.1c.ru/8.2/data/spreadsheet'/>\r\n";
    for (minor, writable) in [(92, true), (93, false), (93, true)] {
        let mut client = Client::new(&root, "ru");
        let hello = client.request("initialize", &json!({"apiVersion":{"major":1,"minor":minor},"client":{"name":"replace-external","version":"1"},"allowPropertyEdits":writable}));
        assert_eq!(
            hello["capabilities"]["externalSpreadsheetTemplateImport"].is_object(),
            minor == 93 && writable
        );
        assert_eq!(
            hello["capabilities"]["externalSpreadsheetCellEditing"] == true,
            writable
        );
        let opened = client.request("workspace/open", &json!({"start":{"value":root,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false}));
        let project = &opened["projects"][0];
        let mut args = json!({"sessionId":opened["sessionId"],"projectId":project["projectId"],"generation":project["generation"],
            "objectId":format!("{id_kind}:Notice/template:Layout")});
        let read = client.response("metadata/externalSpreadsheetTemplate", &args);
        if minor < 93 {
            assert_eq!(read["error"]["code"], -32601);
            client.finish();
            continue;
        }
        let info = &read["result"];
        assert_eq!(info["writable"], writable);
        assert_eq!(info["paths"].as_array().unwrap().len(), 3);
        assert_eq!(info["paths"][0]["value"], "Notice.xml");
        assert_eq!(
            info["paths"][2]["value"],
            "Notice/Templates/Layout/Ext/Template.xml"
        );
        args["snapshot"] = info["snapshot"].clone();
        args["bytes"] = json!(updated.len());
        args["digest"] = json!(snapshot_bytes(updated));
        let mut creation = args.clone();
        creation["name"] = json!("NotACreateRoute");
        assert!(
            client.response("metadata/externalSpreadsheetTemplateImportBegin", &creation)["error"]
                .is_object()
        );
        let begin = client.response("metadata/externalSpreadsheetTemplateImportBegin", &args);
        if !writable {
            assert!(begin["error"].is_object());
            assert_eq!(fs::read_to_string(&body).unwrap(), CELL_BODY);
            client.finish();
            continue;
        }
        args["uploadId"] = begin["result"]["uploadId"].clone();
        args["offset"] = json!(0);
        args["data"] = json!(STANDARD.encode(updated));
        assert!(
            client.response("metadata/reportSpreadsheetTemplateImportChunk", &args)["error"]
                .is_object()
        );
        client.request("metadata/externalSpreadsheetTemplateImportChunk", &args);
        let plan = client.request("metadata/externalSpreadsheetTemplateImportPreview", &args);
        assert_eq!(
            plan["paths"],
            json!(["Notice/Templates/Layout/Ext/Template.xml"])
        );
        assert_eq!(fs::read_to_string(&body).unwrap(), CELL_BODY);
        args["outputSnapshot"] = json!(snapshot_bytes(b"wrong"));
        assert!(
            client.response("metadata/externalSpreadsheetTemplateImportApply", &args)["error"]
                .is_object()
        );
        args["outputSnapshot"] = plan["outputSnapshot"].clone();
        let applied = client.request("metadata/externalSpreadsheetTemplateImportApply", &args);
        assert_eq!(applied["resultSnapshot"], plan["resultSnapshot"]);
        args["generation"] = applied["generation"].clone();
        assert!(
            client.response("metadata/externalSpreadsheetTemplateImportApply", &args)["error"]
                .is_object()
        );
        assert_eq!(fs::read(&body).unwrap(), updated);
        assert_eq!(fs::read_to_string(&owner).unwrap(), owner_xml);
        assert_eq!(fs::read_to_string(&template).unwrap(), template_xml);
        client.finish();
    }
}

#[derive(Clone, Copy)]
enum CreatedExternalTemplate {
    Spreadsheet,
    Text,
    Binary,
}

#[test]
fn external_template_creation_is_separate_and_preserves_existing_templates() {
    for kind in [
        CreatedExternalTemplate::Spreadsheet,
        CreatedExternalTemplate::Text,
        CreatedExternalTemplate::Binary,
    ] {
        check_external_creation(
            ProjectType::Processing,
            "ExternalDataProcessor",
            "data-processor",
            "2.20",
            kind,
        );
        check_external_creation(
            ProjectType::Report,
            "ExternalReport",
            "report",
            "2.21",
            kind,
        );
        check_external_creation(
            ProjectType::Processing,
            "ExternalDataProcessor",
            "data-processor",
            "2.22",
            kind,
        );
    }
}

fn upload_external_creation(
    client: &mut Client,
    args: &mut serde_json::Value,
    candidate: &[u8],
    prefix: &str,
) -> serde_json::Value {
    let begin = client.request(&format!("{prefix}CreateBegin"), args);
    args["uploadId"] = begin["uploadId"].clone();
    args["offset"] = json!(0);
    args["data"] = json!(STANDARD.encode(candidate));
    assert!(client.response(&format!("{prefix}ImportChunk"), args)["error"].is_object());
    client.request(&format!("{prefix}CreateChunk"), args);
    client.request(&format!("{prefix}CreatePreview"), args)
}

const fn external_creation_case(
    kind: CreatedExternalTemplate,
) -> (u32, &'static str, &'static str, &'static [u8], &'static str) {
    match kind {
        CreatedExternalTemplate::Text => (
            96,
            "TextDocument",
            "txt",
            "\u{feff}Первая\r\nВторая".as_bytes(),
            "externalTextTemplate",
        ),
        CreatedExternalTemplate::Spreadsheet => (
            94,
            "SpreadsheetDocument",
            "xml",
            b"\xef\xbb\xbf<document xmlns='http://v8.1c.ru/8.2/data/spreadsheet'/>\r\n",
            "externalSpreadsheetTemplate",
        ),
        CreatedExternalTemplate::Binary => (
            98,
            "BinaryData",
            "bin",
            b"\x00\xffopaque",
            "externalBinaryTemplate",
        ),
    }
}

fn check_external_creation(
    project_type: ProjectType,
    tag: &str,
    id_kind: &str,
    version: &str,
    kind: CreatedExternalTemplate,
) {
    let dir = support::TestDir::new();
    let root = dir.0.join("create-external-sheet");
    let [owner, template, existing_body] =
        external_sheet_fixture(&root, project_type, tag, version);
    let owner_xml = fs::read_to_string(&owner).unwrap();
    let template_xml = fs::read_to_string(&template).unwrap();
    let (api, template_type, ext, candidate, capability) = external_creation_case(kind);
    let prefix = format!("metadata/{capability}");
    let payload = format!("Notice/Templates/NewSheet/Ext/Template.{ext}");
    let created_body = root.join("src").join(&payload);
    for (minor, writable) in [(api - 1, true), (api, false), (api, true)] {
        let mut client = Client::new(&root, "ru");
        let hello = client.request("initialize", &json!({"apiVersion":{"major":1,"minor":minor},"client":{"name":"create-external","version":"1"},"allowPropertyEdits":writable}));
        assert_eq!(
            hello["capabilities"][format!("{capability}Create")].is_object(),
            minor == api && writable
        );
        assert_eq!(
            hello["capabilities"][format!("{capability}Import")].is_object(),
            writable
        );
        let opened = client.request("workspace/open", &json!({"start":{"value":root,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false}));
        let project = &opened["projects"][0];
        let mut args = json!({"sessionId":opened["sessionId"],"projectId":project["projectId"],"generation":project["generation"],
            "externalObject":format!("{id_kind}:Notice"),"name":"NewSheet","bytes":candidate.len(),"digest":snapshot_bytes(candidate)});
        let begin = client.response(&format!("{prefix}CreateBegin"), &args);
        if minor < api || !writable {
            assert!(begin["error"].is_object());
            if minor < api {
                assert_eq!(begin["error"]["code"], -32601);
            }
            assert!(!created_body.exists());
            client.finish();
            continue;
        }
        let plan = upload_external_creation(&mut client, &mut args, candidate, &prefix);
        assert_eq!(
            plan["objectId"],
            format!("{id_kind}:Notice/template:NewSheet")
        );
        let paths = |field: &str| {
            plan[field]
                .as_array()
                .unwrap()
                .iter()
                .map(|path| path["value"].as_str().unwrap())
                .collect::<std::collections::BTreeSet<_>>()
        };
        assert_eq!(
            paths("paths"),
            std::collections::BTreeSet::from([
                "Notice/Templates/NewSheet.xml",
                payload.as_str(),
                "Notice.xml"
            ])
        );
        assert!(paths("inputs").contains("Notice.xml"));
        assert!(!created_body.exists());
        args["outputSnapshot"] = json!(snapshot_bytes(b"wrong"));
        assert!(client.response(&format!("{prefix}CreateApply"), &args)["error"].is_object());
        args["outputSnapshot"] = plan["outputSnapshot"].clone();
        fs::write(&owner, format!("{owner_xml}\n")).unwrap();
        assert!(client.response(&format!("{prefix}CreateApply"), &args)["error"].is_object());
        assert!(!created_body.exists());
        fs::write(&owner, &owner_xml).unwrap();
        let plan = upload_external_creation(&mut client, &mut args, candidate, &prefix);
        args["outputSnapshot"] = plan["outputSnapshot"].clone();
        let saved = client.request(&format!("{prefix}CreateApply"), &args);
        assert_eq!(saved["objectId"], plan["objectId"]);
        assert_eq!(saved["outputSnapshot"], plan["outputSnapshot"]);
        args["generation"] = saved["generation"].clone();
        assert!(client.response(&format!("{prefix}CreateApply"), &args)["error"].is_object());
        assert_eq!(fs::read(&created_body).unwrap(), candidate);
        let new_descriptor =
            fs::read_to_string(root.join("src/Notice/Templates/NewSheet.xml")).unwrap();
        assert!(new_descriptor.contains(&format!("version=\"{version}\">")));
        assert!(new_descriptor.contains(&format!("<TemplateType>{template_type}</TemplateType>")));
        assert!(
            fs::read_to_string(&owner)
                .unwrap()
                .contains("<Template>NewSheet</Template>")
        );
        assert_eq!(fs::read_to_string(&template).unwrap(), template_xml);
        assert_eq!(fs::read_to_string(&existing_body).unwrap(), CELL_BODY);
        client.finish();
    }
}

#[test]
fn spreadsheet_layout_negotiates_144_and_is_read_only_until_exact_cell_apply() {
    for (kind, id) in [
        (None, "common-template:Sheet"),
        (Some("Document"), "document:Notice/template:Sheet"),
        (Some("Report"), "report:Notice/template:Sheet"),
        (
            Some("DataProcessor"),
            "data-processor:Notice/template:Sheet",
        ),
    ] {
        let dir = support::TestDir::new();
        let root = dir.0.join("layout");
        create::create(&root, &ProjectConfig::new(ProjectType::Configuration)).unwrap();
        let (_, payload) = cell_fixture(&root, kind, "2.20");
        for (minor, writable) in [(143, true), (144, false), (144, true)] {
            let mut client = Client::new(&root, "ru");
            let hello = client.request("initialize", &json!({"apiVersion":{"major":1,"minor":minor},"client":{"name":"spreadsheet-layout","version":"1"},"allowPropertyEdits":writable}));
            assert_eq!(
                hello["capabilities"]["spreadsheetLayout"] == true,
                minor >= 144
            );
            let opened = client.request("workspace/open", &json!({"start":{"value":root,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false}));
            let project = &opened["projects"][0];
            let mut args = json!({"sessionId":opened["sessionId"],"projectId":project["projectId"],"generation":project["generation"],"objectId":id});
            let response = client.response("metadata/spreadsheetLayout", &args);
            if minor < 144 {
                assert_eq!(response["error"]["code"], -32601);
            } else {
                let result = &response["result"];
                assert_eq!(result["writable"], writable);
                assert_eq!(result["layout"]["rowCount"], 2);
                assert_eq!(result["layout"]["columnCount"], 1);
                assert_eq!(result["layout"]["rows"][0]["index"], 1);
                assert_eq!(result["layout"]["rows"][0]["cells"][0]["texts"]["ru"], "До");
                assert_eq!(
                    result["layout"]["rows"][0]["cells"][0]["editableLanguages"],
                    json!(["ru"])
                );
                args["cell"] = json!({"row":1,"column":0,"language":"ru"});
                let current = client.request("metadata/spreadsheetCell", &args);
                assert_eq!(current["snapshot"], result["snapshot"]);
                assert_eq!(current["paths"], result["paths"]);
                assert_eq!(current["writable"], writable);
            }
            assert_eq!(fs::read_to_string(&payload).unwrap(), CELL_BODY);
            client.finish();
        }
    }
}

#[test]
fn spreadsheet_pngs_are_lazy_snapshot_bound_and_available_in_read_only_mode() {
    let dir = support::TestDir::new();
    let root = dir.0.join("drawing");
    create::create(&root, &ProjectConfig::new(ProjectType::Configuration)).unwrap();
    let (_, payload) = cell_fixture(&root, Some("Document"), "2.20");
    let png = "iVBORw0KGgoAAAANSUhEUgAAABAAAAAQCAYAAAAf8/9hAAAAG0lEQVR4nGO4IK/9nxTMgA5GDRg1YJgYMAoYAGugLiDhQUo8AAAAAElFTkSuQmCC";
    let body = CELL_BODY.replace("</document>", &format!("<picture><index>0</index><picture t='false'>{png}</picture></picture><drawing><drawingType>Picture</drawingType><id>1</id><beginRow>1</beginRow><beginRowOffset>0</beginRowOffset><endRow>2</endRow><endRowOffset>0</endRowOffset><beginColumn>0</beginColumn><beginColumnOffset>0</beginColumnOffset><endColumn>1</endColumn><endColumnOffset>0</endColumnOffset><zOrder>1</zOrder><pictureIndex>1</pictureIndex><pictureSize>Proportionally</pictureSize></drawing></document>"));
    fs::write(&payload, &body).unwrap();
    for minor in [144, 145] {
        let mut client = Client::new(&root, "ru");
        let hello=client.request("initialize",&json!({"apiVersion":{"major":1,"minor":minor},"client":{"name":"spreadsheet-pictures","version":"1"},"allowPropertyEdits":false}));
        assert_eq!(
            hello["capabilities"]["spreadsheetPictures"] == true,
            minor == 145
        );
        let opened=client.request("workspace/open",&json!({"start":{"value":root,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false}));
        let project = &opened["projects"][0];
        let mut args = json!({"sessionId":opened["sessionId"],"projectId":project["projectId"],"generation":project["generation"],"objectId":"document:Notice/template:Sheet"});
        let layout = client.request("metadata/spreadsheetLayout", &args);
        assert_eq!(layout["writable"], false);
        assert_eq!(layout["layout"]["pictures"][0]["available"], true);
        assert_eq!(layout["layout"]["drawings"][0]["pictureIndex"], 1);
        assert!(!layout.to_string().contains(png));
        args["snapshot"] = layout["snapshot"].clone();
        args["pictureIndices"] = json!([1, 2]);
        let response = client.response("metadata/spreadsheetPictures", &args);
        if minor == 144 {
            assert_eq!(response["error"]["code"], -32601);
        } else {
            let pictures = &response["result"]["pictures"];
            assert_eq!(pictures[0]["status"], "ready");
            assert_eq!(pictures[0]["data"], png);
            assert_eq!(pictures[0]["width"], 16);
            assert_eq!(pictures[1]["status"], "missing");
            args["snapshot"] = json!(snapshot_bytes(b"stale"));
            assert!(client.response("metadata/spreadsheetPictures", &args)["error"].is_object());
        }
        assert_eq!(fs::read_to_string(&payload).unwrap(), body);
        client.finish();
    }
}

#[test]
fn spreadsheet_format_is_api_146_and_only_publishes_reviewed_copy_on_write() {
    for (minor, writable, version, kind) in [
        (145, true, "2.20", None),
        (146, false, "2.20", None),
        (146, true, "2.22", None),
        (146, true, "2.20", Some("Document")),
        (146, true, "2.20", Some("Report")),
        (146, true, "2.20", Some("DataProcessor")),
        (146, true, "2.22", Some("Document")),
        (146, true, "2.20", None),
    ] {
        let dir = support::TestDir::new();
        let root = dir.0.join("format");
        create::create(&root, &ProjectConfig::new(ProjectType::Configuration)).unwrap();
        let (_, payload) = cell_fixture(&root, kind, version);
        let body = CELL_BODY.replace("<tl>","<f>1</f><tl>").replace("</document>","<format><font>0</font><horizontalAlignment>Left</horizontalAlignment></format></document>");
        fs::write(&payload, &body).unwrap();
        let mut client = Client::new(&root, "ru");
        let hello = client.request("initialize",&json!({"apiVersion":{"major":1,"minor":minor},"client":{"name":"format-test","version":"1"},"allowPropertyEdits":writable}));
        assert_eq!(
            hello["capabilities"]["spreadsheetFormat"] == true,
            minor == 146 && writable
        );
        let opened=client.request("workspace/open",&json!({"start":{"value":root,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false}));
        let project = &opened["projects"][0];
        let mut args = json!({"sessionId":opened["sessionId"],"projectId":project["projectId"],"generation":project["generation"],"objectId":match kind { None => "common-template:Sheet", Some("Document") => "document:Notice/template:Sheet", Some("Report") => "report:Notice/template:Sheet", _ => "data-processor:Notice/template:Sheet" }});
        let layout = client.request("metadata/spreadsheetLayout", &args);
        let allowed = minor == 146 && writable && version == "2.20";
        assert_eq!(layout["formatWritable"], allowed);
        args["snapshot"] = layout["snapshot"].clone();
        args["cell"] = json!({"row":1,"column":0});
        args["patch"] = json!({"backColor":"#DCEBFA","horizontalAlignment":"Right"});
        let response = client.response("metadata/spreadsheetFormatPreview", &args);
        if allowed {
            let plan = &response["result"];
            assert_eq!(plan["before"]["horizontalAlignment"], "Left");
            assert_eq!(plan["after"]["backColor"], "#DCEBFA");
            assert_eq!(plan["changed"], true);
            assert_eq!(fs::read_to_string(&payload).unwrap(), body);
            args["outputSnapshot"] = json!(snapshot_bytes(b"wrong"));
            assert!(client.response("metadata/spreadsheetFormatApply", &args)["error"].is_object());
            args["outputSnapshot"] = plan["outputSnapshot"].clone();
            let result = client.request("metadata/spreadsheetFormatApply", &args);
            assert_eq!(result["resultSnapshot"], plan["resultSnapshot"]);
            args["generation"] = result["generation"].clone();
            let layout = client.request("metadata/spreadsheetLayout", &args);
            assert_eq!(layout["snapshot"], result["resultSnapshot"]);
            assert_eq!(layout["layout"]["rows"][0]["cells"][0]["format"], 2);
            assert_eq!(layout["layout"]["formats"][1]["backColor"], "#DCEBFA");
            assert!(client.response("metadata/spreadsheetFormatApply", &args)["error"].is_object());
        } else {
            assert!(response["error"].is_object());
            assert_eq!(fs::read_to_string(&payload).unwrap(), body);
        }
        client.finish();
    }
}

#[test]
fn blank_spreadsheet_creation_requires_api_147_and_exact_review() {
    for (minor, writable) in [(146, true), (147, false), (147, true)] {
        let dir = support::TestDir::new();
        let root = dir.0.join("blank");
        create::create(&root, &ProjectConfig::new(ProjectType::Configuration)).unwrap();
        let config = root.join("src/Configuration.xml");
        let initial = b"<MetaDataObject xmlns='http://v8.1c.ru/8.3/MDClasses' version='2.20'><Configuration uuid='11111111-1111-4111-8111-111111111111'><Properties><Name>Test</Name></Properties><ChildObjects/></Configuration></MetaDataObject>";
        fs::write(&config, initial).unwrap();
        let payload = root.join("src/CommonTemplates/Blank/Ext/Template.xml");
        let mut client = Client::new(&root, "ru");
        let hello=client.request("initialize",&json!({"apiVersion":{"major":1,"minor":minor},"client":{"name":"blank-test","version":"1"},"allowPropertyEdits":writable}));
        let allowed = minor >= 147 && writable;
        assert_eq!(hello["capabilities"]["spreadsheetCreate"] == true, allowed);
        let open=client.request("workspace/open",&json!({"start":{"value":root,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false}));
        let project = &open["projects"][0];
        let mut args = json!({"sessionId":open["sessionId"],"projectId":project["projectId"],"generation":project["generation"],"spec":{"name":"Blank","rows":10,"columns":8,"language":"ru"}});
        let response = client.response("metadata/spreadsheetCreatePreview", &args);
        if !allowed {
            assert!(response["error"].is_object());
            assert!(!payload.exists());
            client.finish();
            continue;
        }
        let plan = &response["result"];
        assert_eq!(plan["objectId"], "common-template:Blank");
        assert_eq!(fs::read(&config).unwrap(), initial);
        args["prepared"] = plan["prepared"].clone();
        args["spec"]["rows"] = json!(11);
        assert!(client.response("metadata/spreadsheetCreateApply", &args)["error"].is_object());
        assert!(!payload.exists());
        args["spec"]["rows"] = json!(10);
        let result = client.request("metadata/spreadsheetCreateApply", &args);
        assert_eq!(result["objectId"], plan["objectId"]);
        assert!(payload.exists());
        args["generation"] = result["generation"].clone();
        args["objectId"] = result["objectId"].clone();
        let view = client.request("metadata/spreadsheetLayout", &args);
        assert_eq!(view["layout"]["rowCount"], 10);
        assert_eq!(view["layout"]["columnCount"], 8);
        assert!(client.response("metadata/spreadsheetCreateApply", &args)["error"].is_object());
        client.finish();
    }
}

#[test]
fn spreadsheet_insert_rpc_negotiates_148_and_is_atomic() {
    for (minor, writable) in [(147, true), (148, false), (148, true)] {
        let dir = support::TestDir::new();
        let root = dir.0.join("insert");
        create::create(&root, &ProjectConfig::new(ProjectType::Configuration)).unwrap();
        let (_, payload) = cell_fixture(&root, None, "2.20");
        let blank = concat!(
            "<document xmlns=\"http://v8.1c.ru/8.2/data/spreadsheet\" xmlns:v8=\"http://v8.1c.ru/8.1/data/core\">",
            "<languageSettings><currentLanguage>ru</currentLanguage><defaultLanguage>ru</defaultLanguage><languageInfo><id>ru</id></languageInfo></languageSettings>",
            "<columns><size>8</size></columns><rowsItem><index>0</index><row><empty>true</empty></row></rowsItem>",
            "<templateMode>true</templateMode><defaultFormatIndex>1</defaultFormatIndex><height>10</height><vgRows>10</vgRows><format><width>72</width></format></document>"
        );
        fs::write(&payload, blank).unwrap();
        let mut client = Client::new(&root, "ru");
        let hello=client.request("initialize",&json!({"apiVersion":{"major":1,"minor":minor},"client":{"name":"insert-test","version":"1"},"allowPropertyEdits":writable}));
        let allowed = minor >= 148 && writable;
        assert_eq!(hello["capabilities"]["spreadsheetInsert"] == true, allowed);
        let opened=client.request("workspace/open",&json!({"start":{"value":root,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false}));
        let project = &opened["projects"][0];
        let mut args = json!({"sessionId":opened["sessionId"],"projectId":project["projectId"],"generation":project["generation"],"objectId":"common-template:Sheet"});
        let layout = client.request("metadata/spreadsheetLayout", &args);
        assert_eq!(layout["insertWritable"], allowed);
        args["snapshot"] = layout["snapshot"].clone();
        args["cells"] = json!([{"row":0,"column":0,"content":{"kind":"text","text":"Новая"}},{"row":1,"column":2,"content":{"kind":"parameter","name":"Товар"}}]);
        let response = client.response("metadata/spreadsheetInsertPreview", &args);
        if !allowed {
            assert!(response["error"].is_object());
            assert_eq!(fs::read_to_string(&payload).unwrap(), blank);
            client.finish();
            continue;
        }
        let plan = &response["result"];
        assert_eq!(plan["inserted"], 2);
        assert_eq!(fs::read_to_string(&payload).unwrap(), blank);
        args["outputSnapshot"] = json!(snapshot_bytes(b"wrong"));
        assert!(client.response("metadata/spreadsheetInsertApply", &args)["error"].is_object());
        assert_eq!(fs::read_to_string(&payload).unwrap(), blank);
        args["outputSnapshot"] = plan["outputSnapshot"].clone();
        let result = client.request("metadata/spreadsheetInsertApply", &args);
        assert_eq!(result["resultSnapshot"], plan["resultSnapshot"]);
        args["generation"] = result["generation"].clone();
        let view = client.request("metadata/spreadsheetLayout", &args);
        assert_eq!(
            view["layout"]["rows"][0]["cells"][0]["texts"]["ru"],
            "Новая"
        );
        assert_eq!(view["layout"]["rows"][1]["cells"][0]["parameter"], "Товар");
        assert!(client.response("metadata/spreadsheetInsertApply", &args)["error"].is_object());
        client.finish();
    }
}

#[test]
fn spreadsheet_styles_rpc_negotiates_149_and_keeps_exact_style_map() {
    for (minor, writable) in [(148, true), (149, false), (149, true)] {
        let dir = support::TestDir::new();
        let root = dir.0.join("styles");
        create::create(&root, &ProjectConfig::new(ProjectType::Configuration)).unwrap();
        let (_, payload) = cell_fixture(&root, None, "2.20");
        let blank = concat!(
            "<document xmlns=\"http://v8.1c.ru/8.2/data/spreadsheet\" xmlns:v8=\"http://v8.1c.ru/8.1/data/core\" xmlns:style=\"http://v8.1c.ru/8.1/data/ui/style\" xmlns:v8ui=\"http://v8.1c.ru/8.1/data/ui\" xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\">",
            "<languageSettings><currentLanguage>ru</currentLanguage><defaultLanguage>ru</defaultLanguage><languageInfo><id>ru</id></languageInfo></languageSettings>",
            "<columns><size>8</size></columns><rowsItem><index>0</index><row><empty>true</empty></row></rowsItem>",
            "<templateMode>true</templateMode><defaultFormatIndex>1</defaultFormatIndex><height>10</height><vgRows>10</vgRows><format><width>72</width></format></document>"
        );
        fs::write(&payload, blank).unwrap();
        let mut client = Client::new(&root, "ru");
        let hello=client.request("initialize",&json!({"apiVersion":{"major":1,"minor":minor},"client":{"name":"style-test","version":"1"},"allowPropertyEdits":writable}));
        let allowed = minor >= 149 && writable;
        assert_eq!(hello["capabilities"]["spreadsheetStyles"] == true, allowed);
        let opened=client.request("workspace/open",&json!({"start":{"value":root,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false}));
        let project = &opened["projects"][0];
        let mut args = json!({"sessionId":opened["sessionId"],"projectId":project["projectId"],"generation":project["generation"],"objectId":"common-template:Sheet"});
        let layout = client.request("metadata/spreadsheetLayout", &args);
        assert_eq!(layout["styleWritable"], allowed);
        args["snapshot"] = layout["snapshot"].clone();
        args["styles"] = json!({"fonts":[{"key":"main","spec":{"name":"Arial","height":12.3,"decorations":["bold","italic"],"kind":"Absolute","scale":100}}],
        "lines":[{"key":"solid","spec":{"kind":"cell","width":2,"gap":false,"style":"Solid"}}],
        "formats":[{"key":"header","spec":{"font":{"key":"main"},"bottomBorder":{"key":"solid"},"verticalAlignment":"Bottom","fillType":"Text"}}]});
        let response = client.response("metadata/spreadsheetStylesPreview", &args);
        if !allowed {
            assert!(response["error"].is_object());
            assert_eq!(fs::read_to_string(&payload).unwrap(), blank);
            client.finish();
            continue;
        }
        let plan = &response["result"];
        assert_eq!(plan["formatIds"]["header"], 2);
        assert_eq!(fs::read_to_string(&payload).unwrap(), blank);
        args["outputSnapshot"] = json!(snapshot_bytes(b"wrong"));
        assert!(client.response("metadata/spreadsheetStylesApply", &args)["error"].is_object());
        args["outputSnapshot"] = plan["outputSnapshot"].clone();
        let result = client.request("metadata/spreadsheetStylesApply", &args);
        assert_eq!(result["resultSnapshot"], plan["resultSnapshot"]);
        args["generation"] = result["generation"].clone();
        let layout = client.request("metadata/spreadsheetLayout", &args);
        assert!((layout["layout"]["fonts"][0]["height"].as_f64().unwrap() - 12.3).abs() < 0.001);
        assert_eq!(layout["layout"]["lines"][0]["kind"], "cell");
        assert_eq!(layout["layout"]["lines"][0]["style"], "Solid");
        assert_eq!(
            layout["layout"]["formats"][1]["verticalAlignment"],
            "Bottom"
        );
        assert!(client.response("metadata/spreadsheetStylesApply", &args)["error"].is_object());
        client.finish();
    }
}

#[test]
fn spreadsheet_geometry_rpc_negotiates_150_and_keeps_exact_scope_map() {
    for (minor, writable) in [(149, true), (150, false), (150, true)] {
        let dir = support::TestDir::new();
        let root = dir.0.join("geometry");
        create::create(&root, &ProjectConfig::new(ProjectType::Configuration)).unwrap();
        let (_, payload) = cell_fixture(&root, None, "2.20");
        let blank = concat!(
            "<document xmlns=\"http://v8.1c.ru/8.2/data/spreadsheet\" xmlns:v8=\"http://v8.1c.ru/8.1/data/core\" xmlns:style=\"http://v8.1c.ru/8.1/data/ui/style\" xmlns:v8ui=\"http://v8.1c.ru/8.1/data/ui\" xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\">",
            "<languageSettings><currentLanguage>ru</currentLanguage><defaultLanguage>ru</defaultLanguage><languageInfo><id>ru</id></languageInfo></languageSettings>",
            "<columns><size>8</size></columns><rowsItem><index>0</index><row><empty>true</empty></row></rowsItem>",
            "<templateMode>true</templateMode><defaultFormatIndex>1</defaultFormatIndex><height>10</height><vgRows>10</vgRows><format><width>72</width></format></document>"
        );
        fs::write(&payload, blank).unwrap();
        let mut client = Client::new(&root, "ru");
        let hello=client.request("initialize",&json!({"apiVersion":{"major":1,"minor":minor},"client":{"name":"style-test","version":"1"},"allowPropertyEdits":writable}));
        let allowed = minor >= 150 && writable;
        assert_eq!(
            hello["capabilities"]["spreadsheetGeometry"] == true,
            allowed
        );
        let opened=client.request("workspace/open",&json!({"start":{"value":root,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false}));
        let project = &opened["projects"][0];
        let mut args = json!({"sessionId":opened["sessionId"],"projectId":project["projectId"],"generation":project["generation"],"objectId":"common-template:Sheet"});
        let layout = client.request("metadata/spreadsheetLayout", &args);
        assert_eq!(layout["geometryWritable"], allowed);
        args["snapshot"] = layout["snapshot"].clone();
        args["geometry"] = json!({"columnSets":[{"target":{"create":"detail"},"size":3,"columns":[{"index":0,"formatIndex":1}]}],"rows":[{"row":1,"scope":{"key":"detail"}}]});
        let response = client.response("metadata/spreadsheetGeometryPreview", &args);
        if !allowed {
            assert!(response["error"].is_object());
            assert_eq!(fs::read_to_string(&payload).unwrap(), blank);
            client.finish();
            continue;
        }
        let plan = &response["result"];
        let detail = plan["columnSetIds"]["detail"].clone();
        assert_eq!(detail.as_str().unwrap().len(), 36);
        assert_eq!(fs::read_to_string(&payload).unwrap(), blank);
        args["outputSnapshot"] = json!(snapshot_bytes(b"wrong"));
        assert!(client.response("metadata/spreadsheetGeometryApply", &args)["error"].is_object());
        args["outputSnapshot"] = plan["outputSnapshot"].clone();
        let result = client.request("metadata/spreadsheetGeometryApply", &args);
        assert_eq!(result["resultSnapshot"], plan["resultSnapshot"]);
        args["generation"] = result["generation"].clone();
        let layout = client.request("metadata/spreadsheetLayout", &args);
        assert_eq!(layout["layout"]["columnSets"][1]["id"], detail);
        assert_eq!(layout["layout"]["rows"][1]["columnsId"], detail);
        assert!(client.response("metadata/spreadsheetGeometryApply", &args)["error"].is_object());
        client.finish();
    }
}

#[test]
fn spreadsheet_regions_rpc_negotiates_151_and_preserves_regions() {
    for (minor, writable) in [(150, true), (151, false), (151, true)] {
        let dir = support::TestDir::new();
        let root = dir.0.join("regions");
        create::create(&root, &ProjectConfig::new(ProjectType::Configuration)).unwrap();
        let (_, payload) = cell_fixture(&root, None, "2.20");
        let blank = concat!(
            "<document xmlns=\"http://v8.1c.ru/8.2/data/spreadsheet\" xmlns:v8=\"http://v8.1c.ru/8.1/data/core\" xmlns:style=\"http://v8.1c.ru/8.1/data/ui/style\" xmlns:v8ui=\"http://v8.1c.ru/8.1/data/ui\" xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\">",
            "<languageSettings><currentLanguage>ru</currentLanguage><defaultLanguage>ru</defaultLanguage><languageInfo><id>ru</id></languageInfo></languageSettings>",
            "<columns><size>8</size></columns><rowsItem><index>0</index><row><empty>true</empty></row></rowsItem>",
            "<templateMode>true</templateMode><defaultFormatIndex>1</defaultFormatIndex><height>10</height><vgRows>10</vgRows><format><width>72</width></format></document>"
        );
        fs::write(&payload, blank).unwrap();
        let mut client = Client::new(&root, "ru");
        let hello=client.request("initialize",&json!({"apiVersion":{"major":1,"minor":minor},"client":{"name":"style-test","version":"1"},"allowPropertyEdits":writable}));
        let allowed = minor >= 151 && writable;
        assert_eq!(hello["capabilities"]["spreadsheetRegions"] == true, allowed);
        let opened=client.request("workspace/open",&json!({"start":{"value":root,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false}));
        let project = &opened["projects"][0];
        let mut args = json!({"sessionId":opened["sessionId"],"projectId":project["projectId"],"generation":project["generation"],"objectId":"common-template:Sheet"});
        let layout = client.request("metadata/spreadsheetLayout", &args);
        assert_eq!(layout["regionsWritable"], allowed);
        args["snapshot"] = layout["snapshot"].clone();
        args["regions"] = json!({"areas":[{"name":"Шапка","kind":"Rows","beginRow":0,"endRow":1,"beginColumn":-1,"endColumn":-1}],"merges":[{"row":0,"column":0,"endRow":0,"endColumn":1}],"removeAreas":[],"unmerge":[]});
        let response = client.response("metadata/spreadsheetRegionsPreview", &args);
        if !allowed {
            assert!(response["error"].is_object());
            assert_eq!(fs::read_to_string(&payload).unwrap(), blank);
            client.finish();
            continue;
        }
        let plan = &response["result"];
        assert_eq!(plan["addedAreas"], 1);
        assert_eq!(plan["merged"], 1);
        assert_eq!(fs::read_to_string(&payload).unwrap(), blank);
        args["outputSnapshot"] = json!(snapshot_bytes(b"wrong"));
        assert!(client.response("metadata/spreadsheetRegionsApply", &args)["error"].is_object());
        args["outputSnapshot"] = plan["outputSnapshot"].clone();
        let result = client.request("metadata/spreadsheetRegionsApply", &args);
        assert_eq!(result["resultSnapshot"], plan["resultSnapshot"]);
        args["generation"] = result["generation"].clone();
        let layout = client.request("metadata/spreadsheetLayout", &args);
        assert_eq!(layout["layout"]["areas"][0]["name"], "Шапка");
        assert_eq!(layout["layout"]["merges"][0]["endColumn"], 1);
        assert!(client.response("metadata/spreadsheetRegionsApply", &args)["error"].is_object());
        client.finish();
    }
}

#[test]
fn spreadsheet_drawings_rpc_negotiates_152_and_preserves_exact_names() {
    for (minor, writable) in [(151, true), (152, false), (152, true)] {
        let dir = support::TestDir::new();
        let root = dir.0.join("drawings");
        create::create(&root, &ProjectConfig::new(ProjectType::Configuration)).unwrap();
        let (_, payload) = cell_fixture(&root, None, "2.20");
        let blank = concat!(
            "<document xmlns=\"http://v8.1c.ru/8.2/data/spreadsheet\" xmlns:v8=\"http://v8.1c.ru/8.1/data/core\" xmlns:style=\"http://v8.1c.ru/8.1/data/ui/style\" xmlns:v8ui=\"http://v8.1c.ru/8.1/data/ui\" xmlns:xs=\"http://www.w3.org/2001/XMLSchema\" xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\">",
            "<languageSettings><currentLanguage>ru</currentLanguage><defaultLanguage>ru</defaultLanguage><languageInfo><id>ru</id></languageInfo></languageSettings>",
            "<columns><size>8</size></columns><rowsItem><index>0</index><row><empty>true</empty></row></rowsItem>",
            "<templateMode>true</templateMode><defaultFormatIndex>1</defaultFormatIndex><height>10</height><vgRows>10</vgRows><format><width>72</width></format></document>"
        );
        fs::write(&payload, blank).unwrap();
        let mut client = Client::new(&root, "ru");
        let hello=client.request("initialize",&json!({"apiVersion":{"major":1,"minor":minor},"client":{"name":"style-test","version":"1"},"allowPropertyEdits":writable}));
        let allowed = minor >= 152 && writable;
        assert_eq!(
            hello["capabilities"]["spreadsheetDrawings"] == true,
            allowed
        );
        let opened=client.request("workspace/open",&json!({"start":{"value":root,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false}));
        let project = &opened["projects"][0];
        let mut args = json!({"sessionId":opened["sessionId"],"projectId":project["projectId"],"generation":project["generation"],"objectId":"common-template:Sheet"});
        let layout = client.request("metadata/spreadsheetLayout", &args);
        assert_eq!(layout["drawingsWritable"], allowed);
        args["snapshot"] = layout["snapshot"].clone();
        args["drawings"] = json!({"pictures":[{"key":"pic","spec":{"kind":"empty"}}],"drawings":[{"key":"mark","kind":"Picture","formatIndex":1,"beginRow":1,"endRow":3,"beginColumn":1,"endColumn":3,"beginRowOffset":0,"endRowOffset":0,"beginColumnOffset":0,"endColumnOffset":0,"autoSize":false,"pictureSize":"Proportionally","zOrder":2,"picture":{"key":"pic"},"names":["Печать"]}]});
        let response = client.response("metadata/spreadsheetDrawingsPreview", &args);
        if !allowed {
            assert!(response["error"].is_object());
            assert_eq!(fs::read_to_string(&payload).unwrap(), blank);
            client.finish();
            continue;
        }
        let plan = &response["result"];
        assert_eq!(plan["addedDrawings"], 1);
        assert_eq!(plan["addedPictures"], 1);
        assert_eq!(plan["drawingIds"]["mark"], 1);
        assert_eq!(plan["pictureIds"]["pic"], 1);
        assert_eq!(fs::read_to_string(&payload).unwrap(), blank);
        args["outputSnapshot"] = json!(snapshot_bytes(b"wrong"));
        assert!(client.response("metadata/spreadsheetDrawingsApply", &args)["error"].is_object());
        args["outputSnapshot"] = plan["outputSnapshot"].clone();
        let result = client.request("metadata/spreadsheetDrawingsApply", &args);
        assert_eq!(result["resultSnapshot"], plan["resultSnapshot"]);
        args["generation"] = result["generation"].clone();
        let layout = client.request("metadata/spreadsheetLayout", &args);
        assert_eq!(layout["layout"]["drawings"][0]["names"][0], "Печать");
        assert_eq!(layout["layout"]["drawings"][0]["pictureIndex"], 1);
        assert_eq!(layout["layout"]["pictures"][0]["placeholder"], true);
        assert!(client.response("metadata/spreadsheetDrawingsApply", &args)["error"].is_object());
        client.finish();
    }
}

#[test]
fn spreadsheet_references_rpc_negotiates_153_and_works_read_only() {
    for minor in [152, 153] {
        let dir = support::TestDir::new();
        let root = dir.0.join("references");
        create::create(&root, &ProjectConfig::new(ProjectType::Configuration)).unwrap();
        let (_, payload) = cell_fixture(&root, None, "2.20");
        let blank = concat!(
            "<document xmlns=\"http://v8.1c.ru/8.2/data/spreadsheet\">",
            "<columns><size>8</size></columns><rowsItem><index>0</index><row><empty>true</empty></row></rowsItem>",
            "<namedItem><name>Шапка</name><area><type>Rows</type><beginRow>0</beginRow><endRow>1</endRow><beginColumn>-1</beginColumn><endColumn>-1</endColumn></area></namedItem>",
            "<templateMode>true</templateMode><height>10</height><vgRows>10</vgRows></document>"
        );
        fs::write(&payload, blank).unwrap();
        // The fixture's source lives beside the descriptor; use its declared root.
        let module = payload
            .ancestors()
            .nth(4)
            .unwrap()
            .join("Ext/ManagedApplicationModule.bsl");
        fs::create_dir_all(module.parent().unwrap()).unwrap();
        fs::write(
            &module,
            "A = ПолучитьОбщийМакет(\"Sheet\").ПолучитьОбласть(\"Шапка\");",
        )
        .unwrap();
        let mut client = Client::new(&root, "ru");
        let hello=client.request("initialize",&json!({"apiVersion":{"major":1,"minor":minor},"client":{"name":"references-test","version":"1"},"allowPropertyEdits":false}));
        assert_eq!(
            hello["capabilities"]["spreadsheetReferences"] == true,
            minor >= 153
        );
        let opened=client.request("workspace/open",&json!({"start":{"value":root,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false}));
        let project = &opened["projects"][0];
        let mut args = json!({"sessionId":opened["sessionId"],"projectId":project["projectId"],"generation":project["generation"],"objectId":"common-template:Sheet"});
        let layout = client.request("metadata/spreadsheetLayout", &args);
        args["snapshot"] = layout["snapshot"].clone();
        args["query"] = json!("area:Шапка");
        let response = client.response("metadata/spreadsheetReferences", &args);
        if minor == 153 {
            let result = &response["result"];
            assert_eq!(result["total"], 1);
            assert_eq!(result["items"][0]["confidence"], "explicitTemplate");
            assert_eq!(result["dynamicReferencesUnknown"], true);
            args["snapshot"] = json!(snapshot_bytes(b"wrong"));
            assert!(client.response("metadata/spreadsheetReferences", &args)["error"].is_object());
        } else {
            assert!(response["error"].is_object());
        }
        assert_eq!(fs::read_to_string(&payload).unwrap(), blank);
        client.finish();
    }
}

#[test]
fn spreadsheet_diagnostics_rpc_negotiates_154_and_read_only_location() {
    for minor in [153, 154] {
        let dir = support::TestDir::new();
        let root = dir.0.join("diagnostics");
        create::create(&root, &ProjectConfig::new(ProjectType::Configuration)).unwrap();
        let (_, payload) = cell_fixture(&root, None, "2.20");
        let broken = concat!(
            "<document xmlns=\"http://v8.1c.ru/8.2/data/spreadsheet\">",
            "<columns><size>8</size></columns><rowsItem><index>2</index><row><c><i>3</i><c><f>999</f></c></c></row></rowsItem>",
            "<templateMode>true</templateMode><height>10</height><vgRows>10</vgRows><format><width>72</width></format></document>"
        );
        fs::write(&payload, broken).unwrap();
        let mut client = Client::new(&root, "ru");
        let hello=client.request("initialize",&json!({"apiVersion":{"major":1,"minor":minor},"client":{"name":"diagnostics-test","version":"1"},"allowPropertyEdits":false}));
        assert_eq!(
            hello["capabilities"]["spreadsheetDiagnostics"] == true,
            minor >= 154
        );
        let opened=client.request("workspace/open",&json!({"start":{"value":root,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false}));
        let project = &opened["projects"][0];
        let mut args = json!({"sessionId":opened["sessionId"],"projectId":project["projectId"],"generation":project["generation"],"objectId":"common-template:Sheet"});
        let layout = client.request("metadata/spreadsheetLayout", &args);
        args["snapshot"] = layout["snapshot"].clone();
        let response = client.response("metadata/spreadsheetDiagnostics", &args);
        if minor == 154 {
            let result = &response["result"];
            assert_eq!(result["errors"], 1);
            assert_eq!(
                result["items"][0]["location"],
                json!({"row":2,"column":3,"columnsId":null})
            );
            args["snapshot"] = json!(snapshot_bytes(b"wrong"));
            assert!(client.response("metadata/spreadsheetDiagnostics", &args)["error"].is_object());
        } else {
            assert!(response["error"].is_object());
        }
        assert_eq!(fs::read_to_string(&payload).unwrap(), broken);
        client.finish();
    }
}

#[test]
fn spreadsheet_replace_rpc_negotiates_155_and_preserves_reviewed_bytes() {
    for (kind, minor, writable) in [
        (None, 154, true),
        (None, 155, false),
        (None, 155, true),
        (Some("Document"), 155, true),
        (Some("Report"), 155, true),
        (Some("DataProcessor"), 155, true),
    ] {
        let dir = support::TestDir::new();
        let root = dir.0.join("replace");
        create::create(&root, &ProjectConfig::new(ProjectType::Configuration)).unwrap();
        let (_, payload) = cell_fixture(&root, kind, "2.20");
        let source = CELL_BODY.replace(">До<", ">До до<");
        fs::write(&payload, &source).unwrap();
        let id = match kind {
            Some("Document") => "document:Notice/template:Sheet",
            Some("Report") => "report:Notice/template:Sheet",
            Some("DataProcessor") => "data-processor:Notice/template:Sheet",
            _ => "common-template:Sheet",
        };
        let mut client = Client::new(&root, "ru");
        let hello=client.request("initialize",&json!({"apiVersion":{"major":1,"minor":minor},"client":{"name":"replace-test","version":"1"},"allowPropertyEdits":writable}));
        let allowed = minor >= 155 && writable;
        assert_eq!(
            hello["capabilities"]["spreadsheetReplaceText"] == true,
            allowed
        );
        let opened=client.request("workspace/open",&json!({"start":{"value":root,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false}));
        let project = &opened["projects"][0];
        let mut args = json!({"sessionId":opened["sessionId"],"projectId":project["projectId"],"generation":project["generation"],"objectId":id});
        let layout = client.request("metadata/spreadsheetLayout", &args);
        args["snapshot"] = layout["snapshot"].clone();
        args["replace"] =
            json!({"query":"до","replacement":"После &","language":"ru","caseSensitive":false});
        let response = client.response("metadata/spreadsheetReplaceTextPreview", &args);
        if !allowed {
            assert!(response["error"].is_object());
            assert_eq!(fs::read_to_string(&payload).unwrap(), source);
            client.finish();
            continue;
        }
        let plan = &response["result"];
        assert_eq!(plan["occurrences"], 2);
        assert_eq!(plan["cells"][0]["after"], "После & После &");
        assert_eq!(fs::read_to_string(&payload).unwrap(), source);
        args["outputSnapshot"] = json!(snapshot_bytes(b"wrong"));
        assert!(
            client.response("metadata/spreadsheetReplaceTextApply", &args)["error"].is_object()
        );
        args["outputSnapshot"] = plan["outputSnapshot"].clone();
        let applied = client.request("metadata/spreadsheetReplaceTextApply", &args);
        assert_eq!(applied["resultSnapshot"], plan["resultSnapshot"]);
        assert_eq!(
            fs::read_to_string(&payload).unwrap(),
            source.replace("До до", "После &amp; После &amp;")
        );
        args["generation"] = applied["generation"].clone();
        assert!(
            client.response("metadata/spreadsheetReplaceTextApply", &args)["error"].is_object()
        );
        client.finish();
    }
}

#[test]
fn spreadsheet_paint_rpc_negotiates_156_and_preserves_reviewed_bytes() {
    for (kind, minor, writable) in [
        (None, 155, true),
        (None, 156, false),
        (None, 156, true),
        (Some("Document"), 156, true),
        (Some("Report"), 156, true),
        (Some("DataProcessor"), 156, true),
    ] {
        let dir = support::TestDir::new();
        let root = dir.0.join("paint");
        create::create(&root, &ProjectConfig::new(ProjectType::Configuration)).unwrap();
        let (_, payload) = cell_fixture(&root, kind, "2.20");
        let source = "<document xmlns='http://v8.1c.ru/8.2/data/spreadsheet'><columns><size>2</size></columns><rowsItem><index>1</index><row><c><c><f>1</f></c></c><c><c><f>2</f><parameter>Сумма</parameter></c></c></row></rowsItem><format><backColor>#FF0000</backColor></format><format><fillType>Parameter</fillType></format></document>";
        fs::write(&payload, source).unwrap();
        let id = match kind {
            Some("Document") => "document:Notice/template:Sheet",
            Some("Report") => "report:Notice/template:Sheet",
            Some("DataProcessor") => "data-processor:Notice/template:Sheet",
            _ => "common-template:Sheet",
        };
        let mut client = Client::new(&root, "ru");
        let hello=client.request("initialize",&json!({"apiVersion":{"major":1,"minor":minor},"client":{"name":"paint-test","version":"1"},"allowPropertyEdits":writable}));
        let allowed = minor >= 156 && writable;
        assert_eq!(
            hello["capabilities"]["spreadsheetPaintFormat"] == true,
            allowed
        );
        let opened=client.request("workspace/open",&json!({"start":{"value":root,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false}));
        let project = &opened["projects"][0];
        let mut args = json!({"sessionId":opened["sessionId"],"projectId":project["projectId"],"generation":project["generation"],"objectId":id});
        let layout = client.request("metadata/spreadsheetLayout", &args);
        args["snapshot"] = layout["snapshot"].clone();
        args["paint"] = json!({"sourceRow":1,"sourceColumn":0,"range":{"row":1,"column":1,"endRow":1,"endColumn":1}});
        let response = client.response("metadata/spreadsheetPaintFormatPreview", &args);
        if !allowed {
            assert!(response["error"].is_object());
            assert_eq!(fs::read_to_string(&payload).unwrap(), source);
            client.finish();
            continue;
        }
        let plan = &response["result"];
        assert_eq!(plan["sourceFormat"], 1);
        assert_eq!(plan["cells"][0]["afterFormat"], 3);
        assert_eq!(fs::read_to_string(&payload).unwrap(), source);
        args["outputSnapshot"] = json!(snapshot_bytes(b"wrong"));
        assert!(
            client.response("metadata/spreadsheetPaintFormatApply", &args)["error"].is_object()
        );
        args["outputSnapshot"] = plan["outputSnapshot"].clone();
        let applied = client.request("metadata/spreadsheetPaintFormatApply", &args);
        assert_eq!(applied["resultSnapshot"], plan["resultSnapshot"]);
        assert_eq!(
            fs::read_to_string(&payload).unwrap(),
            source.replace("<f>2</f>", "<f>3</f>").replace("</document>", "<format><backColor>#FF0000</backColor><fillType>Parameter</fillType></format></document>")
        );
        args["generation"] = applied["generation"].clone();
        assert!(
            client.response("metadata/spreadsheetPaintFormatApply", &args)["error"].is_object()
        );
        client.finish();
    }
}

#[test]
fn spreadsheet_history_replays_every_writer_and_rejects_stale_or_older_clients() {
    for (kind, minor, writable) in [
        (None, 156, true),
        (None, 157, false),
        (None, 157, true),
        (Some("Document"), 157, true),
        (Some("Report"), 157, true),
        (Some("DataProcessor"), 157, true),
    ] {
        let dir = support::TestDir::new();
        let root = dir.0.join("history");
        create::create(&root, &ProjectConfig::new(ProjectType::Configuration)).unwrap();
        let (_, payload) = cell_fixture(&root, kind, "2.20");
        let blank = concat!(
            "<document xmlns=\"http://v8.1c.ru/8.2/data/spreadsheet\" xmlns:v8=\"http://v8.1c.ru/8.1/data/core\" xmlns:style=\"http://v8.1c.ru/8.1/data/ui/style\" xmlns:xs=\"http://www.w3.org/2001/XMLSchema\" xmlns:v8ui=\"http://v8.1c.ru/8.1/data/ui\" xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\">",
            "<languageSettings><currentLanguage>ru</currentLanguage><defaultLanguage>ru</defaultLanguage><languageInfo><id>ru</id></languageInfo></languageSettings>",
            "<columns><size>8</size></columns><rowsItem><index>0</index><row><empty>true</empty></row></rowsItem><templateMode>true</templateMode><defaultFormatIndex>1</defaultFormatIndex><height>10</height><vgRows>10</vgRows><format><width>72</width></format></document>"
        );
        fs::write(&payload, blank).unwrap();
        let id = match kind {
            Some("Document") => "document:Notice/template:Sheet",
            Some("Report") => "report:Notice/template:Sheet",
            Some("DataProcessor") => "data-processor:Notice/template:Sheet",
            _ => "common-template:Sheet",
        };
        let mut client = Client::new(&root, "ru");
        let hello=client.request("initialize",&json!({"apiVersion":{"major":1,"minor":minor},"client":{"name":"history-test","version":"1"},"allowPropertyEdits":writable}));
        let allowed = minor >= 157 && writable;
        assert_eq!(hello["capabilities"]["spreadsheetHistory"] == true, allowed);
        let opened=client.request("workspace/open",&json!({"start":{"value":root,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false}));
        let project = &opened["projects"][0];
        let mut context = json!({"sessionId":opened["sessionId"],"projectId":project["projectId"],"generation":project["generation"],"objectId":id});
        let initial = client.request("metadata/spreadsheetLayout", &context);
        context["snapshot"] = initial["snapshot"].clone();
        assert_eq!(initial["history"].is_object(), allowed);
        let mut unavailable = context.clone();
        unavailable["direction"] = json!("undo");
        assert!(
            client.response("metadata/spreadsheetHistoryPreview", &unavailable)["error"]
                .is_object()
        );
        if !allowed {
            client.finish();
            continue;
        }
        let states = spreadsheet_history_write_states(&mut client, &mut context, &payload);
        spreadsheet_history_replay_states(&mut client, &mut context, &payload, &states);
        spreadsheet_history_branch_and_stale(&mut client, &mut context, &payload);
        client.finish();
    }
}

fn spreadsheet_history_write_states(
    client: &mut Client,
    context: &mut Value,
    payload: &std::path::Path,
) -> Vec<(Value, Vec<u8>)> {
    let mut states = vec![(context["snapshot"].clone(), fs::read(payload).unwrap())];
    let operations = [
        (
            "spreadsheetStyles",
            json!({"styles":{"fonts":[],"lines":[],"formats":[{"key":"red","spec":{"backColor":"#AA0000","fillType":"Text"}}]}}),
        ),
        (
            "spreadsheetGeometry",
            json!({"geometry":{"columnSets":[{"target":{"create":"detail"},"size":3,"columns":[{"index":0,"formatIndex":1}]}],"rows":[{"row":7,"scope":{"key":"detail"}}]}}),
        ),
        (
            "spreadsheetInsert",
            json!({"cells":[{"row":0,"column":0,"formatIndex":2,"content":{"kind":"text","text":"До"}},{"row":0,"column":2,"content":{"kind":"parameter","name":"Товар"}}]}),
        ),
        (
            "spreadsheetCell",
            json!({"cell":{"row":0,"column":0,"language":"ru"},"text":"После"}),
        ),
        (
            "spreadsheetFormat",
            json!({"cell":{"row":0,"column":0},"patch":{"textColor":"#123456"}}),
        ),
        (
            "spreadsheetReplaceText",
            json!({"replace":{"query":"После","replacement":"Готово","language":"ru","caseSensitive":true}}),
        ),
        (
            "spreadsheetPaintFormat",
            json!({"paint":{"sourceRow":0,"sourceColumn":0,"range":{"row":0,"column":2,"endRow":0,"endColumn":2}}}),
        ),
        (
            "spreadsheetRegions",
            json!({"regions":{"areas":[{"name":"Шапка","kind":"Rows","beginRow":0,"endRow":1,"beginColumn":-1,"endColumn":-1}],"merges":[{"row":1,"column":0,"endRow":1,"endColumn":1}],"removeAreas":[],"unmerge":[]}}),
        ),
        (
            "spreadsheetDrawings",
            json!({"drawings":{"pictures":[{"key":"pic","spec":{"kind":"empty"}}],"drawings":[{"key":"mark","kind":"Picture","formatIndex":1,"beginRow":2,"endRow":3,"beginColumn":1,"endColumn":3,"beginRowOffset":0,"endRowOffset":0,"beginColumnOffset":0,"endColumnOffset":0,"autoSize":false,"pictureSize":"Proportionally","zOrder":2,"picture":{"key":"pic"},"names":["Печать"]}]}}),
        ),
    ];
    for (prefix, payload_args) in operations {
        eprintln!("history writer {prefix}");
        let mut args = context.clone();
        args.as_object_mut()
            .unwrap()
            .extend(payload_args.as_object().unwrap().clone());
        let before = fs::read(payload).unwrap();
        let plan = client.request(&format!("metadata/{prefix}Preview"), &args);
        assert_eq!(plan["changed"], true, "{prefix}");
        assert_eq!(fs::read(payload).unwrap(), before);
        args["outputSnapshot"] = plan["outputSnapshot"].clone();
        let applied = client.request(&format!("metadata/{prefix}Apply"), &args);
        assert_eq!(applied["resultSnapshot"], plan["resultSnapshot"]);
        context["generation"] = applied["generation"].clone();
        context["snapshot"] = applied["resultSnapshot"].clone();
        let current = client.request("metadata/spreadsheetLayout", context);
        assert_eq!(
            current["history"],
            json!({"undo":true,"redo":false}),
            "{prefix}"
        );
        states.push((context["snapshot"].clone(), fs::read(payload).unwrap()));
    }
    states
}

fn spreadsheet_history_replay_states(
    client: &mut Client,
    context: &mut Value,
    payload: &std::path::Path,
    states: &[(Value, Vec<u8>)],
) {
    for (direction, indices) in [
        ("undo", (0..states.len() - 1).rev().collect::<Vec<_>>()),
        ("redo", (1..states.len()).collect()),
    ] {
        for i in indices {
            let mut args = context.clone();
            args["direction"] = json!(direction);
            let before = fs::read(payload).unwrap();
            let plan = client.request("metadata/spreadsheetHistoryPreview", &args);
            assert_eq!(plan["resultSnapshot"], states[i].0);
            assert_eq!(fs::read(payload).unwrap(), before);
            args["outputSnapshot"] = json!(snapshot_bytes(b"wrong"));
            assert!(
                client.response("metadata/spreadsheetHistoryApply", &args)["error"].is_object()
            );
            assert_eq!(fs::read(payload).unwrap(), before);
            args["outputSnapshot"] = plan["outputSnapshot"].clone();
            let applied = client.request("metadata/spreadsheetHistoryApply", &args);
            assert_eq!(applied["resultSnapshot"], states[i].0);
            assert_eq!(fs::read(payload).unwrap(), states[i].1);
            context["snapshot"] = applied["resultSnapshot"].clone();
            context["generation"] = applied["generation"].clone();
            let current = client.request("metadata/spreadsheetLayout", context);
            assert_eq!(
                current["history"],
                json!({"undo":i>0,"redo":i+1<states.len()})
            );
        }
    }
}

fn spreadsheet_history_branch_and_stale(
    client: &mut Client,
    context: &mut Value,
    payload: &std::path::Path,
) {
    // A new edit after undo must discard the redo branch, not the prior undo chain.
    let mut fork = context.clone();
    fork["direction"] = json!("undo");
    let plan = client.request("metadata/spreadsheetHistoryPreview", &fork);
    fork["outputSnapshot"] = plan["outputSnapshot"].clone();
    let applied = client.request("metadata/spreadsheetHistoryApply", &fork);
    context["snapshot"] = applied["resultSnapshot"].clone();
    context["generation"] = applied["generation"].clone();
    assert_eq!(
        client.request("metadata/spreadsheetLayout", context)["history"]["redo"],
        true
    );
    let mut edit = context.clone();
    edit["replace"] =
        json!({"query":"Готово","replacement":"Ветка","language":"ru","caseSensitive":true});
    let plan = client.request("metadata/spreadsheetReplaceTextPreview", &edit);
    edit["outputSnapshot"] = plan["outputSnapshot"].clone();
    let applied = client.request("metadata/spreadsheetReplaceTextApply", &edit);
    context["snapshot"] = applied["resultSnapshot"].clone();
    context["generation"] = applied["generation"].clone();
    assert_eq!(
        client.request("metadata/spreadsheetLayout", context)["history"],
        json!({"undo":true,"redo":false})
    );
    let mut args = context.clone();
    args["direction"] = json!("undo");
    let plan = client.request("metadata/spreadsheetHistoryPreview", &args);
    args["outputSnapshot"] = plan["outputSnapshot"].clone();
    let mut external = fs::read(payload).unwrap();
    external.extend_from_slice(b"\n");
    fs::write(payload, &external).unwrap();
    assert!(client.response("metadata/spreadsheetHistoryApply", &args)["error"].is_object());
    assert_eq!(fs::read(payload).unwrap(), external);
}

#[test]
fn spreadsheet_rename_negotiates_158_and_replays_exact_history() {
    for (kind, minor, writable) in [
        (None, 157, true),
        (None, 158, false),
        (None, 158, true),
        (Some("Document"), 158, true),
        (Some("Report"), 158, true),
        (Some("DataProcessor"), 158, true),
    ] {
        let dir = support::TestDir::new();
        let root = dir.0.join("rename-layout");
        create::create(&root, &ProjectConfig::new(ProjectType::Configuration)).unwrap();
        let (_, payload) = cell_fixture(&root, kind, "2.20");
        let original = "<document xmlns='http://v8.1c.ru/8.2/data/spreadsheet' xmlns:v8='http://v8.1c.ru/8.1/data/core' xmlns:xsi='http://www.w3.org/2001/XMLSchema-instance'><columns><size>3</size></columns><rowsItem><index>0</index><row><c><c><f>1</f><parameter>Сумма</parameter><detailParameter>Деталь</detailParameter></c></c><c><c><f>2</f><tl><v8:item><v8:lang>ru</v8:lang><v8:content>[Сумма]</v8:content></v8:item></tl></c></c></row></rowsItem><format><fillType>Parameter</fillType></format><format><fillType>Template</fillType></format><namedItem xsi:type='NamedItemCells'><name>Сумма</name><area><type>Rows</type><beginRow>0</beginRow><endRow>0</endRow><beginColumn>-1</beginColumn><endColumn>-1</endColumn></area></namedItem></document>";
        fs::write(&payload, original).unwrap();
        let id = match kind {
            Some("Document") => "document:Notice/template:Sheet",
            Some("Report") => "report:Notice/template:Sheet",
            Some("DataProcessor") => "data-processor:Notice/template:Sheet",
            _ => "common-template:Sheet",
        };
        let mut client = Client::new(&root, "ru");
        let hello=client.request("initialize",&json!({"apiVersion":{"major":1,"minor":minor},"client":{"name":"rename-layout-test","version":"1"},"allowPropertyEdits":writable}));
        let allowed = minor >= 158 && writable;
        assert_eq!(
            hello["capabilities"]["spreadsheetRenameLayout"] == true,
            allowed
        );
        let opened=client.request("workspace/open",&json!({"start":{"value":root,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false}));
        let project = &opened["projects"][0];
        let context = json!({"sessionId":opened["sessionId"],"projectId":project["projectId"],"generation":project["generation"],"objectId":id});
        let layout = client.request("metadata/spreadsheetLayout", &context);
        let mut args = context.clone();
        args["snapshot"] = layout["snapshot"].clone();
        args["rename"] = json!({"kind":"parameter","from":"Сумма","to":"Стоимость","acknowledgeCodeUnchanged":true});
        let response = client.response("metadata/spreadsheetRenameLayoutPreview", &args);
        if !allowed {
            assert!(response["error"].is_object());
            assert_eq!(fs::read_to_string(&payload).unwrap(), original);
            client.finish();
            continue;
        }
        let plan = &response["result"];
        assert_eq!(plan["total"], 2);
        assert_eq!(plan["codeUnchanged"], true);
        assert_eq!(fs::read_to_string(&payload).unwrap(), original);
        args["outputSnapshot"] = json!(snapshot_bytes(b"wrong"));
        assert!(
            client.response("metadata/spreadsheetRenameLayoutApply", &args)["error"].is_object()
        );
        args["outputSnapshot"] = plan["outputSnapshot"].clone();
        let result = client.request("metadata/spreadsheetRenameLayoutApply", &args);
        assert_eq!(result["resultSnapshot"], plan["resultSnapshot"]);
        let expected = original
            .replace(
                "<parameter>Сумма</parameter>",
                "<parameter>Стоимость</parameter>",
            )
            .replace("[Сумма]", "[Стоимость]");
        assert_eq!(fs::read_to_string(&payload).unwrap(), expected);
        let mut replay = context;
        replay["generation"] = result["generation"].clone();
        replay["snapshot"] = result["resultSnapshot"].clone();
        replay["direction"] = json!("undo");
        let undo = client.request("metadata/spreadsheetHistoryPreview", &replay);
        replay["outputSnapshot"] = undo["outputSnapshot"].clone();
        let undone = client.request("metadata/spreadsheetHistoryApply", &replay);
        assert_eq!(undone["resultSnapshot"], layout["snapshot"]);
        assert_eq!(fs::read_to_string(&payload).unwrap(), original);
        client.finish();
    }
}

#[test]
fn spreadsheet_copy_negotiates_159_and_replays_exact_history() {
    for (kind, minor, writable) in [
        (None, 158, true),
        (None, 159, false),
        (None, 159, true),
        (Some("Document"), 159, true),
        (Some("Report"), 159, true),
        (Some("DataProcessor"), 159, true),
    ] {
        let dir = support::TestDir::new();
        let root = dir.0.join("copy-range");
        create::create(&root, &ProjectConfig::new(ProjectType::Configuration)).unwrap();
        let (_, payload) = cell_fixture(&root, kind, "2.20");
        let original = "<document xmlns='http://v8.1c.ru/8.2/data/spreadsheet' xmlns:v8='http://v8.1c.ru/8.1/data/core'><languageSettings><currentLanguage>ru</currentLanguage><languageInfo><id>ru</id></languageInfo></languageSettings><columns><size>4</size></columns><height>6</height><rowsItem><index>0</index><row><c><c><f>1</f><parameter>Сумма</parameter><detailParameter>Деталь</detailParameter></c></c><c><c><f>2</f><tl><v8:item><v8:lang>ru</v8:lang><v8:content>[Сумма]</v8:content></v8:item></tl></c></c></row></rowsItem><rowsItem><index>1</index><indexTo>3</indexTo><row><empty>true</empty></row></rowsItem><merge><r>0</r><c>1</c><w>1</w></merge><format><fillType>Parameter</fillType></format><format><fillType>Template</fillType></format></document>";
        fs::write(&payload, original).unwrap();
        let id = match kind {
            Some("Document") => "document:Notice/template:Sheet",
            Some("Report") => "report:Notice/template:Sheet",
            Some("DataProcessor") => "data-processor:Notice/template:Sheet",
            _ => "common-template:Sheet",
        };
        let mut client = Client::new(&root, "ru");
        let hello=client.request("initialize",&json!({"apiVersion":{"major":1,"minor":minor},"client":{"name":"copy-range-test","version":"1"},"allowPropertyEdits":writable}));
        let allowed = minor >= 159 && writable;
        assert_eq!(
            hello["capabilities"]["spreadsheetCopyRange"] == true,
            allowed
        );
        let opened=client.request("workspace/open",&json!({"start":{"value":root,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false}));
        let project = &opened["projects"][0];
        let context = json!({"sessionId":opened["sessionId"],"projectId":project["projectId"],"generation":project["generation"],"objectId":id});
        let layout = client.request("metadata/spreadsheetLayout", &context);
        let mut args = context.clone();
        args["snapshot"] = layout["snapshot"].clone();
        args["copy"] = json!({"source":{"row":0,"column":0,"endRow":0,"endColumn":2},"destination":{"row":2,"column":0}});
        let response = client.response("metadata/spreadsheetCopyRangePreview", &args);
        if !allowed {
            assert!(response["error"].is_object());
            assert_eq!(fs::read_to_string(&payload).unwrap(), original);
            client.finish();
            continue;
        }
        let plan = &response["result"];
        assert_eq!(plan["cells"].as_array().unwrap().len(), 2);
        assert_eq!(
            plan["merges"],
            json!([{"row":2,"column":1,"endRow":2,"endColumn":2}])
        );
        assert_eq!(fs::read_to_string(&payload).unwrap(), original);
        args["outputSnapshot"] = json!(snapshot_bytes(b"wrong"));
        assert!(client.response("metadata/spreadsheetCopyRangeApply", &args)["error"].is_object());
        args["outputSnapshot"] = plan["outputSnapshot"].clone();
        let result = client.request("metadata/spreadsheetCopyRangeApply", &args);
        assert_eq!(result["resultSnapshot"], plan["resultSnapshot"]);
        let actual = fs::read_to_string(&payload).unwrap();
        assert_eq!(actual.matches("<parameter>Сумма</parameter>").count(), 2);
        assert!(!actual.contains("<indexTo>3</indexTo>"));
        assert!(actual.contains("<merge><r>2</r><c>1</c><w>1</w></merge>"));
        let mut replay = context;
        replay["generation"] = result["generation"].clone();
        replay["snapshot"] = result["resultSnapshot"].clone();
        replay["direction"] = json!("undo");
        let undo = client.request("metadata/spreadsheetHistoryPreview", &replay);
        replay["outputSnapshot"] = undo["outputSnapshot"].clone();
        let undone = client.request("metadata/spreadsheetHistoryApply", &replay);
        assert_eq!(undone["resultSnapshot"], layout["snapshot"]);
        assert_eq!(fs::read_to_string(&payload).unwrap(), original);
        client.finish();
    }
}
