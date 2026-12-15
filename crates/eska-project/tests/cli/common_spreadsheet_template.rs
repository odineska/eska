use super::{TestDir, command, fs, success};
use serde_json::{Value, json};

#[test]
fn spreadsheet_import_preserves_exact_bytes_and_rejects_stale_or_other_formats() {
    check_spreadsheet_import("2.20");
    check_spreadsheet_import("2.21");
    check_spreadsheet_import("2.22");
}

fn check_spreadsheet_import(version: &str) {
    let stand = TestDir::new();
    let config = stand.0.join("src/Configuration.xml");
    let descriptor = stand.0.join("src/CommonTemplates/Таблица.xml");
    let payload = stand.0.join("src/CommonTemplates/Таблица/Ext/Template.xml");
    let selected = stand.0.join("selected.xml");
    let request = stand.0.join("request.json");
    fs::create_dir_all(payload.parent().unwrap()).unwrap();
    fs::write(
        stand.0.join("eska.toml"),
        "[project]\ntype='configuration'\n",
    )
    .unwrap();
    let root_xml = r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses" version="2.20"><Configuration uuid="11111111-1111-4111-8111-111111111111"><Properties><Name>Demo</Name></Properties><ChildObjects><CommonTemplate>Таблица</CommonTemplate></ChildObjects></Configuration></MetaDataObject>"#;
    let template_xml = r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses" version="2.20"><CommonTemplate uuid="22222222-2222-4222-8222-222222222222"><Properties><Name>Таблица</Name><TemplateType>SpreadsheetDocument</TemplateType></Properties></CommonTemplate></MetaDataObject>"#;
    let body = "\u{feff}<document xmlns=\"http://v8.1c.ru/8.2/data/spreadsheet\"/>\r\n";
    let root = root_xml.replace("2.20", version);
    let metadata = template_xml.replace("2.20", version);
    fs::write(&config, &root).unwrap();
    fs::write(&descriptor, &metadata).unwrap();
    fs::write(&payload, body).unwrap();
    let inspect = || {
        command(&stand.0, "en")
            .args([
                "metadata",
                "common-spreadsheet-template",
                "--object",
                "common-template:Таблица",
            ])
            .output()
            .unwrap()
    };
    let call = |phase: &str, data: &Value| {
        fs::write(&request, serde_json::to_vec(data).unwrap()).unwrap();
        command(&stand.0, "en")
            .args(["metadata", &format!("common-spreadsheet-template-{phase}")])
            .arg(&request)
            .arg("--file")
            .arg(&selected)
            .output()
            .unwrap()
    };
    fs::write(
        &descriptor,
        metadata.replace("SpreadsheetDocument", "DataCompositionSchema"),
    )
    .unwrap();
    assert!(!inspect().status.success());
    fs::write(&descriptor, &metadata).unwrap();
    fs::write(
        &descriptor,
        template_xml.replace("2.20", if version == "2.21" { "2.22" } else { "2.21" }),
    )
    .unwrap();
    assert!(!inspect().status.success());
    fs::write(&config, root_xml.replace("2.20", "2.23")).unwrap();
    assert!(!inspect().status.success());
    fs::write(&config, &root).unwrap();
    fs::write(&descriptor, &metadata).unwrap();
    let current = success(&inspect());
    let mut input = json!({"schemaVersion":1,"objectId":"common-template:Таблица","snapshot":current["result"]["snapshot"]});
    for invalid in [
        "<document/>",
        "<!DOCTYPE document><document xmlns=\"http://v8.1c.ru/8.2/data/spreadsheet\"/>",
        "<document xmlns=\"http://v8.1c.ru/8.2/data/spreadsheet\"><x></document>",
    ] {
        fs::write(&selected, invalid).unwrap();
        assert!(!call("preview", &input).status.success());
    }
    fs::write(&selected, body).unwrap();
    let noop = success(&call("preview", &input));
    assert_eq!(noop["result"]["changed"], false);
    assert_eq!(noop["result"]["paths"], json!([]));
    let large = format!("{body}<!--{}-->\r\n", "x".repeat(5 * 1024 * 1024));
    fs::write(&selected, &large).unwrap();
    let plan = success(&call("preview", &input));
    assert_eq!(
        plan["result"]["paths"],
        json!(["CommonTemplates/Таблица/Ext/Template.xml"])
    );
    assert_eq!(fs::read_to_string(&payload).unwrap(), body);
    input["outputSnapshot"] = plan["result"]["outputSnapshot"].clone();
    fs::write(&selected, format!("{large}\n")).unwrap();
    assert!(!call("apply", &input).status.success());
    fs::write(&selected, &large).unwrap();
    fs::write(&config, format!("{root}\n")).unwrap();
    assert!(!call("apply", &input).status.success());
    fs::write(&config, &root).unwrap();
    success(&call("apply", &input));
    assert_eq!(fs::read(&payload).unwrap(), large.as_bytes());
    assert_eq!(fs::read_to_string(&config).unwrap(), root);
    assert_eq!(fs::read_to_string(&descriptor).unwrap(), metadata);
}

#[test]
fn spreadsheet_creation_uses_reviewed_registration_descriptor_and_only_the_selected_bytes() {
    check_spreadsheet_creation("2.20");
    check_spreadsheet_creation("2.21");
    check_spreadsheet_creation("2.22");
}

fn check_spreadsheet_creation(version: &str) {
    let stand = TestDir::new();
    let config = stand.0.join("src/Configuration.xml");
    let descriptor = stand.0.join("src/CommonTemplates/Таблица.xml");
    let payload = stand.0.join("src/CommonTemplates/Таблица/Ext/Template.xml");
    let selected = stand.0.join("source.xml");
    let request = stand.0.join("request.json");
    fs::create_dir_all(config.parent().unwrap()).unwrap();
    fs::write(
        stand.0.join("eska.toml"),
        "[project]\ntype='configuration'\n",
    )
    .unwrap();
    let initial = r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses" version="2.20"><Configuration uuid="11111111-1111-4111-8111-111111111111"><Properties><Name>Demo</Name></Properties><ChildObjects/></Configuration></MetaDataObject>"#;
    let root = initial.replace("2.20", version);
    let body = "\u{feff}<document xmlns=\"http://v8.1c.ru/8.2/data/spreadsheet\"/>\r\n";
    fs::write(&config, &root).unwrap();
    let call = |kind: &str, phase: &str, data: &Value| {
        fs::write(&request, serde_json::to_vec(data).unwrap()).unwrap();
        command(&stand.0, "en")
            .args([
                "metadata",
                &format!("common-{kind}-template-create-{phase}"),
            ])
            .arg(&request)
            .arg("--file")
            .arg(&selected)
            .output()
            .unwrap()
    };
    let input = json!({"schemaVersion":1,"name":"Таблица"});
    fs::write(&selected, "<document/>").unwrap();
    assert!(!call("spreadsheet", "preview", &input).status.success());
    fs::write(&selected, body).unwrap();
    fs::write(&config, initial.replace("2.20", "2.23")).unwrap();
    assert!(!call("spreadsheet", "preview", &input).status.success());
    fs::write(&config, &root).unwrap();
    let plan = success(&call("spreadsheet", "preview", &input));
    assert_eq!(plan["result"]["files"].as_array().unwrap().len(), 3);
    assert!(!descriptor.exists());
    assert_eq!(fs::read_to_string(&config).unwrap(), root);
    assert!(!call("binary", "apply", &plan).status.success());
    fs::write(&selected, format!("{body}\n")).unwrap();
    assert!(!call("spreadsheet", "apply", &plan).status.success());
    fs::write(&selected, body).unwrap();
    fs::write(&config, format!("{root}\n")).unwrap();
    assert!(!call("spreadsheet", "apply", &plan).status.success());
    fs::write(&config, &root).unwrap();
    fs::create_dir_all(payload.parent().unwrap()).unwrap();
    fs::write(&payload, "foreign").unwrap();
    assert!(!call("spreadsheet", "apply", &plan).status.success());
    assert_eq!(fs::read_to_string(&payload).unwrap(), "foreign");
    fs::remove_dir_all(stand.0.join("src/CommonTemplates")).unwrap();
    success(&call("spreadsheet", "apply", &plan));
    assert_eq!(fs::read(&payload).unwrap(), body.as_bytes());
    assert!(
        fs::read_to_string(&config)
            .unwrap()
            .contains("<CommonTemplate>Таблица</CommonTemplate>")
    );
    assert!(
        fs::read_to_string(&descriptor)
            .unwrap()
            .contains("<TemplateType>SpreadsheetDocument</TemplateType>")
    );
    let created = fs::read_to_string(&descriptor).unwrap();
    assert!(created.contains(&format!("version=\"{version}\">")));
    assert!(created.contains("<CommonTemplate uuid=\""));
    assert!(!created.contains("11111111-1111-4111-8111-111111111111"));
    assert!(!call("spreadsheet", "apply", &plan).status.success());
}

#[test]
fn spreadsheet_cell_text_keeps_other_languages_cells_and_shared_formats_exact() {
    check_spreadsheet_cell_text(false);
    check_spreadsheet_cell_text(true);
}

fn check_spreadsheet_cell_text(report: bool) {
    let stand = TestDir::new();
    let config = stand.0.join("src/Configuration.xml");
    let folder = if report {
        "Reports/Report/Templates"
    } else {
        "CommonTemplates"
    };
    let descriptor = stand.0.join(format!("src/{folder}/Таблица.xml"));
    let payload = stand
        .0
        .join(format!("src/{folder}/Таблица/Ext/Template.xml"));
    let input = stand.0.join("cell.json");
    fs::create_dir_all(payload.parent().unwrap()).unwrap();
    fs::write(
        stand.0.join("eska.toml"),
        "[project]\ntype='configuration'\n",
    )
    .unwrap();
    let root = r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses" version="2.20"><Configuration uuid="11111111-1111-4111-8111-111111111111"><Properties><Name>Demo</Name></Properties><ChildObjects><CommonTemplate>Таблица</CommonTemplate></ChildObjects></Configuration></MetaDataObject>"#;
    let metadata = r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses" version="2.20"><CommonTemplate uuid="22222222-2222-4222-8222-222222222222"><Properties><Name>Таблица</Name><TemplateType>SpreadsheetDocument</TemplateType></Properties></CommonTemplate></MetaDataObject>"#;
    let body = concat!(
        "\u{feff}<?xml version=\"1.0\" encoding=\"UTF-8\"?>\r\n",
        r#"<document xmlns="http://v8.1c.ru/8.2/data/spreadsheet" xmlns:v8="http://v8.1c.ru/8.1/data/core">"#,
        "\r\n",
        "<rowsItem><index>4</index><row>",
        "<c><i>5</i><c><f>1</f><tl><v8:item><v8:lang>ru</v8:lang><v8:content>Один &amp; два</v8:content></v8:item>",
        "<v8:item><v8:lang>en</v8:lang><v8:content>Other language</v8:content></v8:item></tl></c></c>",
        "<c><c><f>1</f><tl><v8:item><v8:lang>ru</v8:lang><v8:content>Covered</v8:content></v8:item></tl></c></c>",
        "<c><i>20</i><c><f>1</f><tl><v8:item><v8:lang>ru</v8:lang><v8:content>Shared</v8:content></v8:item></tl></c></c>",
        "<c><c><f>1</f><parameter>Цена</parameter><tl><v8:item><v8:lang>ru</v8:lang><v8:content>Param</v8:content></v8:item></tl></c></c>",
        "<c><i>22</i><c><f>2</f><tl><v8:item><v8:lang>ru</v8:lang><v8:content>Документ [Номер]</v8:content></v8:item></tl></c></c>",
        "</row></rowsItem><merge><r>4</r><c>5</c><w>7</w></merge>",
        "<namedItem><name>Печать</name></namedItem><format><font>1</font></format><format><fillType>Template</fillType></format>",
        "</document>\r\n",
    );
    let owner = stand.0.join("src/Reports/Report.xml");
    let owner_xml = r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses" version="2.20"><Report uuid="33333333-3333-4333-8333-333333333333"><Properties><Name>Report</Name></Properties><ChildObjects><Template>Таблица</Template></ChildObjects></Report></MetaDataObject>"#;
    let (root, metadata, scope, object_id) = if report {
        fs::write(&owner, owner_xml).unwrap();
        (
            root.replace(
                "<CommonTemplate>Таблица</CommonTemplate>",
                "<Report>Report</Report>",
            ),
            metadata.replace("CommonTemplate", "Template"),
            "report",
            "report:Report/template:Таблица",
        )
    } else {
        (
            root.to_owned(),
            metadata.to_owned(),
            "common",
            "common-template:Таблица",
        )
    };
    fs::write(&config, &root).unwrap();
    fs::write(&descriptor, &metadata).unwrap();
    fs::write(&payload, body).unwrap();
    let invoke = |suffix: &str, args: &Value| {
        fs::write(&input, serde_json::to_vec(args).unwrap()).unwrap();
        command(&stand.0, "en")
            .args(["metadata", &format!("{scope}-spreadsheet-cell{suffix}")])
            .arg(&input)
            .output()
            .unwrap()
    };
    let cell = |column: u32, language: &str| json!({"schemaVersion":1,"objectId":object_id,"cell":{"row":4,"column":column,"language":language}});
    check_spreadsheet_cell_listing(&invoke, &payload, body, object_id);
    if report {
        assert!(
            !command(&stand.0, "en")
                .args(["metadata", "document-spreadsheet-cells"])
                .arg(&input)
                .output()
                .unwrap()
                .status
                .success()
        );
    }
    check_spreadsheet_cell_patch(&invoke, &cell, &payload, &descriptor, body, &metadata);
    assert_eq!(fs::read_to_string(&config).unwrap(), root);
    assert_eq!(fs::read_to_string(&descriptor).unwrap(), metadata);
    if report {
        assert_eq!(fs::read_to_string(owner).unwrap(), owner_xml);
    }
}

fn check_spreadsheet_cell_patch(
    invoke: &impl Fn(&str, &Value) -> std::process::Output,
    cell: &impl Fn(u32, &str) -> Value,
    payload: &std::path::Path,
    descriptor: &std::path::Path,
    body: &str,
    metadata: &str,
) {
    let mut request = cell(5, "ru");
    let state = success(&invoke("", &request));
    assert_eq!(state["result"]["text"], "Один & два");
    assert_eq!(
        success(&invoke("", &cell(20, "ru")))["result"]["text"],
        "Shared"
    );
    assert!(!invoke("", &cell(6, "ru")).status.success());
    assert!(!invoke("", &cell(21, "ru")).status.success());
    assert!(!invoke("", &cell(22, "ru")).status.success());
    assert!(!invoke("", &cell(5, "de")).status.success());
    for variant in [
        body.replace("<index>4</index><row>", "<index>4</index><row><formatIndex>2</formatIndex>"),
        body.replace("</document>", "<defaultFormatIndex>2</defaultFormatIndex></document>"),
        body.replace("</document>", "<columns><columnsItem><index>5</index><column><formatIndex>2</formatIndex></column></columnsItem></columns></document>"),
        body.replace("<f>1</f>", "<f>9999</f>"),
    ] {
        fs::write(payload, variant).unwrap();
        assert!(!invoke("", &cell(5, "ru")).status.success());
    }
    fs::write(payload, body).unwrap();
    request["snapshot"] = state["result"]["snapshot"].clone();
    request["text"] = json!("Один & два");
    let noop = success(&invoke("-preview", &request));
    assert_eq!(noop["result"]["changed"], false);
    assert_eq!(noop["result"]["paths"], json!([]));
    request["outputSnapshot"] = noop["result"]["outputSnapshot"].clone();
    success(&invoke("-apply", &request));
    assert_eq!(fs::read_to_string(payload).unwrap(), body);
    request.as_object_mut().unwrap().remove("outputSnapshot");
    request["text"] = json!("Новый <&>\r\nтекст");
    let plan = success(&invoke("-preview", &request));
    request["outputSnapshot"] = plan["result"]["outputSnapshot"].clone();
    let mut wrong = request.clone();
    wrong["cell"]["language"] = json!("en");
    assert!(!invoke("-apply", &wrong).status.success());
    fs::write(descriptor, format!("{metadata}\n")).unwrap();
    assert!(!invoke("-apply", &request).status.success());
    fs::write(descriptor, metadata).unwrap();
    success(&invoke("-apply", &request));
    assert_eq!(
        fs::read_to_string(payload).unwrap(),
        body.replace("Один &amp; два", "Новый &lt;&amp;&gt;&#xD;&#xA;текст")
    );
    assert_eq!(
        success(&invoke("", &cell(5, "ru")))["result"]["text"],
        request["text"]
    );
    assert!(!invoke("-apply", &request).status.success());
}

fn check_spreadsheet_cell_listing(
    invoke: &impl Fn(&str, &Value) -> std::process::Output,
    payload: &std::path::Path,
    body: &str,
    object_id: &str,
) {
    let mut list = json!({"schemaVersion":1,"objectId":object_id});
    let page = success(&invoke("s", &list));
    assert_eq!(
        page["result"]["items"],
        json!([
            {"address":{"row":4,"column":5,"language":"en"},"excerpt":"Other language"},
            {"address":{"row":4,"column":5,"language":"ru"},"excerpt":"Один & два"},
            {"address":{"row":4,"column":20,"language":"ru"},"excerpt":"Shared"}
        ])
    );
    assert!(page["result"]["next"].is_null());
    let cells = "<c><c><tl><v8:item><v8:lang>ru</v8:lang><v8:content>Строка</v8:content></v8:item></tl></c></c>".repeat(35);
    let many = body.replace(
        "</document>",
        &format!("<rowsItem><index>5</index><row>{cells}</row></rowsItem></document>"),
    );
    fs::write(payload, &many).unwrap();
    let first = success(&invoke("s", &list));
    assert_eq!(first["result"]["items"].as_array().unwrap().len(), 32);
    list["cursor"] = first["result"]["next"].clone();
    let second = success(&invoke("s", &list));
    assert_eq!(second["result"]["items"].as_array().unwrap().len(), 6);
    assert_eq!(second["result"]["items"][0]["address"]["column"], 29);
    assert!(second["result"]["next"].is_null());
    assert_eq!(fs::read_to_string(payload).unwrap(), many);
    fs::write(payload, body).unwrap();
    assert!(!invoke("s", &list).status.success());
}
