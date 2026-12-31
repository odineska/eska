//! The AI interface must read semantic coordinates and use the exact same safe writer as Explorer.
use super::{call, property_sample};
use serde_json::{Value, json};
use std::{fs, path::Path};

const ID: &str = "common-template:AIPrint";
const BODY: &str = r#"<document xmlns="http://v8.1c.ru/8.2/data/spreadsheet" xmlns:v8="http://v8.1c.ru/8.1/data/core">
<columns><size>3</size></columns>
<rowsItem><index>0</index><row><c><c><f>1</f><tl><v8:item><v8:lang>ru</v8:lang><v8:content>Товар</v8:content></v8:item></tl></c></c><c><c><f>1</f><tl><v8:item><v8:lang>ru</v8:lang><v8:content>Количество</v8:content></v8:item></tl></c></c><c><c><f>2</f><parameter>Сумма</parameter><detailParameter>Контрагент</detailParameter></c></c></row></rowsItem>
<format><font>0</font><horizontalAlignment>Left</horizontalAlignment></format><format><fillType>Parameter</fillType><format><v8:item><v8:lang>ru</v8:lang><v8:content>ЧЦ=15; ЧДЦ=2</v8:content></v8:item></format></format>
<font faceName="Arial" height="10" kind="Absolute" scale="100"/><namedItem><name>Шапка</name><area><type>Rows</type><beginRow>0</beginRow><endRow>0</endRow><beginColumn>-1</beginColumn><endColumn>-1</endColumn></area></namedItem>
<drawing><drawingType>Text</drawingType><id>1</id><beginRow>1</beginRow><beginRowOffset>0</beginRowOffset><endRow>2</endRow><endRowOffset>0</endRowOffset><beginColumn>0</beginColumn><beginColumnOffset>0</beginColumnOffset><endColumn>1</endColumn><endColumnOffset>0</endColumnOffset><zOrder>1</zOrder><parameter>Сумма</parameter></drawing>
<namedItem><name>Подпись</name><drawingID>1</drawingID></namedItem><templateMode>true</templateMode><height>3</height><vgRows>3</vgRows></document>"#;

fn fixture() -> (super::support::TestDir, std::path::PathBuf) {
    let dir = property_sample::fixture();
    let config = dir.0.join("src/Configuration.xml");
    fs::write(
        &config,
        fs::read_to_string(&config).unwrap().replace(
            "</ChildObjects>",
            "<CommonTemplate>AIPrint</CommonTemplate></ChildObjects>",
        ),
    )
    .unwrap();
    let body = dir.0.join("src/CommonTemplates/AIPrint/Ext/Template.xml");
    fs::create_dir_all(body.parent().unwrap()).unwrap();
    fs::write(dir.0.join("src/CommonTemplates/AIPrint.xml"),r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses" version="2.20"><CommonTemplate uuid="22222222-2222-4222-8222-222222222222"><Properties><Name>AIPrint</Name><TemplateType>SpreadsheetDocument</TemplateType></Properties></CommonTemplate></MetaDataObject>"#).unwrap();
    fs::write(&body, BODY).unwrap();
    (dir, body)
}
fn read(root: &Path, request: Value, success: bool) -> Value {
    let mut input = json!({});
    input["request"] = request;
    call(
        root,
        &["call", "metadata.spreadsheet_read"],
        Some(&input),
        success,
    )
}
fn edit(root: &Path, tool: &str, request: &Value, write: bool, success: bool) -> Value {
    let mut args = vec!["call", tool];
    if write {
        args.push("--allow-write");
    }
    call(root, &args, Some(&json!({"request":request})), success)
}

#[test]
fn spreadsheet_tools_read_semantic_pages_and_require_the_current_snapshot() {
    let (dir, _) = fixture();
    let root = &dir.0;
    let before = property_sample::files(root);
    let overview = read(
        root,
        json!({"schemaVersion":1,"objectId":ID,"view":"overview"}),
        true,
    );
    let o = &overview["result"];
    assert_eq!(o["cellCount"], 3);
    assert_eq!(o["parameterCount"], 1);
    assert_eq!(o["parameterOccurrences"], 2);
    assert_eq!(o["areaCount"], 1);
    assert_eq!(o["drawingCount"], 1);
    assert_eq!(o["namedDrawingCount"], 1);
    assert_eq!(o["detailParameterOccurrences"], 1);
    assert_eq!(o["templateMode"], true);
    assert_eq!(o["formatWritable"], true);
    let snapshot = &o["snapshot"];
    let columns = read(
        root,
        json!({"schemaVersion":1,"objectId":ID,"view":"columns","snapshot":snapshot}),
        true,
    );
    assert_eq!(columns["result"]["items"][0]["kind"], "columnSet");
    assert_eq!(columns["result"]["items"][0]["size"], 3);
    let formats = read(
        root,
        json!({"schemaVersion":1,"objectId":ID,"view":"formats","snapshot":snapshot}),
        true,
    );
    assert_eq!(
        formats["result"]["items"][1]["format"]["numberFormat"]["ru"],
        "ЧЦ=15; ЧДЦ=2"
    );
    let named = read(
        root,
        json!({"schemaVersion":1,"objectId":ID,"view":"drawings","snapshot":snapshot,"query":"Подпись"}),
        true,
    );
    assert_eq!(named["result"]["items"][0]["names"], json!(["Подпись"]));

    let areas = read(
        root,
        json!({"schemaVersion":1,"objectId":ID,"view":"areas","snapshot":snapshot}),
        true,
    );
    assert_eq!(areas["result"]["items"][0]["name"], "Шапка");
    let mut request = json!({"schemaVersion":1,"objectId":ID,"view":"parameters","snapshot":snapshot,"limit":1,"query":"СУММА"});
    let first = read(root, request.clone(), true);
    assert_eq!(first["result"]["total"], 2);
    assert_eq!(first["result"]["items"][0]["kind"], "cell");
    request["offset"] = first["result"]["nextOffset"].clone();
    let next = read(root, request.clone(), true);
    assert_eq!(next["result"]["items"][0]["kind"], "drawing");
    assert_eq!(next["result"]["items"][0]["drawingId"], 1);
    assert!(next["result"]["nextOffset"].is_null());
    request.as_object_mut().unwrap().remove("snapshot");
    read(root, request, false);
    let cells = read(
        root,
        json!({"schemaVersion":1,"objectId":ID,"view":"cells","snapshot":snapshot,"range":{"startRow":0,"endRow":0,"startColumn":0,"endColumn":1},"query":"ТОВАР"}),
        true,
    );
    assert_eq!(cells["result"]["items"][0]["cell"]["texts"]["ru"], "Товар");
    assert_eq!(
        cells["result"]["formats"][0]["format"]["horizontalAlignment"],
        "Left"
    );
    assert_eq!(cells["result"]["items"][0]["cell"]["formatEditable"], true);
    assert_eq!(property_sample::files(root), before);
}

#[test]
fn spreadsheet_tools_preview_and_apply_text_and_format_reuse_exact_writer() {
    let (dir, body) = fixture();
    let root = &dir.0;
    let original = property_sample::files(root);
    let overview = read(
        root,
        json!({"schemaVersion":1,"objectId":ID,"view":"overview"}),
        true,
    );
    let mut req = json!({"schemaVersion":1,"objectId":ID,"operation":"text","snapshot":overview["result"]["snapshot"],"cell":{"row":0,"column":0,"language":"ru"},"text":"Новый <текст>"});
    let preview = edit(root, "metadata.spreadsheet_preview", &req, false, true);
    assert_eq!(preview["result"]["before"], "Товар");
    assert_eq!(property_sample::files(root), original);
    req["outputSnapshot"] = preview["result"]["outputSnapshot"].clone();
    let rejected = edit(root, "metadata.spreadsheet_apply", &req, false, false);
    assert_eq!(rejected["error"]["kind"], "write_flag_required");
    let mut wrong = req.clone();
    wrong["outputSnapshot"] = json!("a".repeat(64));
    edit(root, "metadata.spreadsheet_apply", &wrong, true, false);
    let mut after_refusal = property_sample::files(root);
    // The established write guard may create its empty lock before reviewing the digest.
    after_refusal.retain(|(path, bytes)| {
        !(path == Path::new(".eska/metadata/write.lock") && bytes.is_empty())
    });
    assert_eq!(after_refusal, original);
    let applied = edit(root, "metadata.spreadsheet_apply", &req, true, true);
    assert_eq!(
        applied["result"]["resultSnapshot"],
        preview["result"]["resultSnapshot"]
    );
    assert_eq!(
        fs::read_to_string(&body).unwrap(),
        BODY.replace("Товар", "Новый &lt;текст&gt;")
    );
    read(
        root,
        json!({"schemaVersion":1,"objectId":ID,"view":"overview","snapshot":overview["result"]["snapshot"]}),
        false,
    );
    let mut format = json!({"schemaVersion":1,"objectId":ID,"operation":"format","snapshot":applied["result"]["resultSnapshot"],"cell":{"row":0,"column":0},"patch":{"backColor":"#DCEBFA","horizontalAlignment":"Right"}});
    let reviewed = edit(root, "metadata.spreadsheet_preview", &format, false, true);
    assert!(reviewed["result"]["changed"].as_bool().unwrap());
    format["outputSnapshot"] = reviewed["result"]["outputSnapshot"].clone();
    let result = edit(root, "metadata.spreadsheet_apply", &format, true, true);
    assert_eq!(
        result["result"]["resultSnapshot"],
        reviewed["result"]["resultSnapshot"]
    );
    let page = read(
        root,
        json!({"schemaVersion":1,"objectId":ID,"view":"cells","snapshot":result["result"]["resultSnapshot"]}),
        true,
    );
    assert_eq!(page["result"]["items"][0]["cell"]["format"], 3);
    assert_eq!(page["result"]["items"][1]["cell"]["format"], 1);
    edit(root, "metadata.spreadsheet_apply", &format, true, false);
}

#[test]
fn spreadsheet_tools_advertise_exact_workflow_and_backend_schema() {
    let (dir, _) = fixture();
    let root = &dir.0;
    let list = call(root, &["list", "--lang", "en-US"], None, true);
    let read_tool = super::workflow::tool(&list, "metadata.spreadsheet_read");
    let preview = super::workflow::tool(&list, "metadata.spreadsheet_preview");
    let apply = super::workflow::tool(&list, "metadata.spreadsheet_apply");
    assert_eq!(preview["workflow"], apply["workflow"]);
    assert_eq!(preview["workflow"]["version"], 2);
    assert_eq!(preview["workflow"]["applyGuard"]["requireChanged"], true);
    assert_eq!(preview["outcomes"]["automaticRetry"], false);
    assert_eq!(apply["outcomes"]["automaticRetry"], false);
    assert_eq!(apply["requiresAllowWrite"], true);
    assert_eq!(read_tool["requiresAllowWrite"], false);
    let overview = read(
        root,
        json!({"schemaVersion":1,"objectId":ID,"view":"overview"}),
        true,
    );
    assert_eq!(overview["result"]["insertWritable"], false);
    for (name, descriptor) in [("preview", preview), ("apply", apply)] {
        let dynamic = overview["result"]["requestSchemas"][name]["oneOf"]
            .as_array()
            .unwrap();
        let offered: Vec<_> = descriptor["inputSchema"]["properties"]["request"]["oneOf"]
            .as_array()
            .unwrap()
            .iter()
            .map(|branch| branch["properties"]["operation"]["const"].clone())
            .collect();
        assert_eq!(
            dynamic
                .iter()
                .map(|branch| branch["properties"]["operation"]["const"].as_str().unwrap())
                .collect::<Vec<_>>(),
            [
                "text",
                "format",
                "replaceText",
                "paintFormat",
                "renameLayout"
            ]
        );
        assert!(
            dynamic
                .iter()
                .all(|branch| offered.contains(&branch["properties"]["operation"]["const"]))
        );
        let format = dynamic
            .iter()
            .find(|branch| branch["properties"]["operation"]["const"] == "format")
            .unwrap();
        assert_eq!(format["properties"]["patch"]["additionalProperties"], false);
        assert!(format["properties"]["patch"]["properties"]["backColor"]["pattern"].is_string());
        assert!(
            offered.contains(&json!("insertCells"))
                && offered.contains(&json!("defineStyles"))
                && offered.contains(&json!("configureGeometry"))
                && offered.contains(&json!("editRegions"))
                && offered.contains(&json!("defineDrawings"))
                && offered.contains(&json!("replaceText"))
                && offered.contains(&json!("paintFormat"))
                && offered.contains(&json!("renameLayout"))
                && offered.contains(&json!("copyRange"))
        );
    }
}

#[test]
fn spreadsheet_creation_tools_make_empty_template_without_file_input() {
    let (dir, _) = fixture();
    let root = &dir.0;
    let before = property_sample::files(&root.join("src"));
    let mut req =
        json!({"schemaVersion":1,"spec":{"name":"BlankAI","rows":10,"columns":8,"language":"ru"}});
    let plan = edit(
        root,
        "metadata.spreadsheet_create_preview",
        &req,
        false,
        true,
    );
    assert_eq!(plan["result"]["objectId"], "common-template:BlankAI");
    assert_eq!(property_sample::files(&root.join("src")), before);
    req["prepared"] = plan["result"]["prepared"].clone();
    edit(
        root,
        "metadata.spreadsheet_create_apply",
        &req,
        false,
        false,
    );
    let mut wrong = req.clone();
    wrong["spec"]["columns"] = json!(9);
    edit(
        root,
        "metadata.spreadsheet_create_apply",
        &wrong,
        true,
        false,
    );
    assert_eq!(property_sample::files(&root.join("src")), before);
    let created = edit(root, "metadata.spreadsheet_create_apply", &req, true, true);
    assert_eq!(created["result"]["objectId"], plan["result"]["objectId"]);
    let overview = read(
        root,
        json!({"schemaVersion":1,"objectId":"common-template:BlankAI","view":"overview"}),
        true,
    );
    assert_eq!(overview["result"]["cellCount"], 0);
    assert_eq!(overview["result"]["rowCount"], 10);
    assert_eq!(overview["result"]["columnCount"], 8);
    edit(root, "metadata.spreadsheet_create_apply", &req, true, false);
}

#[test]
fn spreadsheet_insert_tools_build_typed_sparse_cells_from_blank() {
    let (dir, _) = fixture();
    let root = &dir.0;
    let mut create =
        json!({"schemaVersion":1,"spec":{"name":"InsertAI","rows":10,"columns":8,"language":"ru"}});
    let plan = edit(
        root,
        "metadata.spreadsheet_create_preview",
        &create,
        false,
        true,
    );
    create["prepared"] = plan["result"]["prepared"].clone();
    edit(
        root,
        "metadata.spreadsheet_create_apply",
        &create,
        true,
        true,
    );
    let id = "common-template:InsertAI";
    let before = property_sample::files(&root.join("src"));
    let overview = read(
        root,
        json!({"schemaVersion":1,"objectId":id,"view":"overview"}),
        true,
    );
    assert_eq!(overview["result"]["insertWritable"], true);
    assert_eq!(
        overview["result"]["requestSchemas"]["preview"]["oneOf"]
            .as_array()
            .unwrap()
            .iter()
            .map(|branch| branch["properties"]["operation"]["const"].as_str().unwrap())
            .collect::<Vec<_>>(),
        [
            "text",
            "format",
            "insertCells",
            "copyRange",
            "defineStyles",
            "configureGeometry",
            "editRegions",
            "defineDrawings",
            "replaceText",
            "paintFormat",
            "renameLayout"
        ]
    );
    let mut req = json!({"schemaVersion":1,"objectId":id,"snapshot":overview["result"]["snapshot"],"operation":"insertCells","cells":[
        {"row":0,"column":0,"content":{"kind":"text","text":"Заголовок"}},
        {"row":0,"column":2,"content":{"kind":"parameter","name":"Товар","detailParameter":"Номенклатура"}},
        {"row":0,"column":4,"content":{"kind":"template","text":"Счет [Номер]"}},
        {"row":2,"column":6,"content":{"kind":"styleOnly"},"patch":{"backColor":"#DCEBFA"}},
        {"row":4,"column":1,"content":{"kind":"text","text":"Подвал"}}
    ]});
    let plan = edit(root, "metadata.spreadsheet_preview", &req, false, true);
    assert_eq!(plan["result"]["inserted"], 5);
    assert_eq!(property_sample::files(&root.join("src")), before);
    req["outputSnapshot"] = plan["result"]["outputSnapshot"].clone();
    edit(root, "metadata.spreadsheet_apply", &req, false, false);
    let mut wrong = req.clone();
    wrong["cells"][0]["column"] = json!(1);
    edit(root, "metadata.spreadsheet_apply", &wrong, true, false);
    assert_eq!(property_sample::files(&root.join("src")), before);
    let result = edit(root, "metadata.spreadsheet_apply", &req, true, true);
    assert_eq!(
        result["result"]["resultSnapshot"],
        plan["result"]["resultSnapshot"]
    );
    let cells = read(
        root,
        json!({"schemaVersion":1,"objectId":id,"view":"cells","snapshot":result["result"]["resultSnapshot"]}),
        true,
    );
    assert_eq!(cells["result"]["total"], 5);
    assert_eq!(cells["result"]["items"][1]["cell"]["parameter"], "Товар");
    assert_eq!(
        cells["result"]["items"][1]["cell"]["detailParameter"],
        "Номенклатура"
    );
    assert_eq!(
        cells["result"]["items"][2]["cell"]["texts"]["ru"],
        "Счет [Номер]"
    );
    edit(root, "metadata.spreadsheet_apply", &req, true, false);
    req["snapshot"] = result["result"]["resultSnapshot"].clone();
    req.as_object_mut().unwrap().remove("outputSnapshot");
    edit(root, "metadata.spreadsheet_preview", &req, false, false);
}

#[test]
fn spreadsheet_define_styles_tools_map_font_line_and_format_indices() {
    let (dir, _) = fixture();
    let root = &dir.0;
    let mut create =
        json!({"schemaVersion":1,"spec":{"name":"StylesAI","rows":10,"columns":8,"language":"ru"}});
    let plan = edit(
        root,
        "metadata.spreadsheet_create_preview",
        &create,
        false,
        true,
    );
    create["prepared"] = plan["result"]["prepared"].clone();
    edit(
        root,
        "metadata.spreadsheet_create_apply",
        &create,
        true,
        true,
    );
    let id = "common-template:StylesAI";
    let before = property_sample::files(&root.join("src"));
    let overview = read(
        root,
        json!({"schemaVersion":1,"objectId":id,"view":"overview"}),
        true,
    );
    assert_eq!(overview["result"]["styleWritable"], true);
    let mut req = json!({"schemaVersion":1,"objectId":id,"snapshot":overview["result"]["snapshot"],"operation":"defineStyles","styles":{
        "fonts":[{"key":"heading","spec":{"name":"Arial","height":14.3,"decorations":["bold"],"kind":"Absolute","scale":100}}],
        "lines":[{"key":"solid","spec":{"kind":"cell","width":1,"gap":false,"style":"Solid"}},{"key":"dots","spec":{"kind":"drawing","width":1,"gap":false,"style":"Dotted"}}],
        "formats":[{"key":"header","spec":{"font":{"key":"heading"},"bottomBorder":{"key":"solid"},"horizontalAlignment":"Center","fillType":"Text"}},
                   {"key":"drawing","spec":{"drawingBorder":{"key":"dots"},"hyperLink":false}}]
    }});
    let plan = edit(root, "metadata.spreadsheet_preview", &req, false, true);
    assert_eq!(plan["result"]["fontIds"]["heading"], 0);
    assert_eq!(plan["result"]["addedLines"], 2);
    assert_eq!(property_sample::files(&root.join("src")), before);
    req["outputSnapshot"] = plan["result"]["outputSnapshot"].clone();
    edit(root, "metadata.spreadsheet_apply", &req, false, false);
    let mut wrong = req.clone();
    wrong["styles"]["fonts"][0]["spec"]["height"] = json!(12.3);
    edit(root, "metadata.spreadsheet_apply", &wrong, true, false);
    assert_eq!(property_sample::files(&root.join("src")), before);
    let result = edit(root, "metadata.spreadsheet_apply", &req, true, true);
    assert_eq!(
        result["result"]["resultSnapshot"],
        plan["result"]["resultSnapshot"]
    );
    let lines = read(
        root,
        json!({"schemaVersion":1,"objectId":id,"view":"lines","snapshot":result["result"]["resultSnapshot"]}),
        true,
    );
    assert_eq!(lines["result"]["items"][0]["line"]["kind"], "cell");
    assert_eq!(lines["result"]["items"][1]["line"]["kind"], "drawing");
    req["snapshot"] = result["result"]["resultSnapshot"].clone();
    req.as_object_mut().unwrap().remove("outputSnapshot");
    let reused = edit(root, "metadata.spreadsheet_preview", &req, false, true);
    assert_eq!(reused["result"]["changed"], false);
    assert_eq!(reused["result"]["formatIds"], result["result"]["formatIds"]);
    // Reuse the explicitly mapped native format in a new cell, no raw XML.
    let mut insert = json!({"schemaVersion":1,"objectId":id,"operation":"insertCells","snapshot":result["result"]["resultSnapshot"],"cells":[
        {"row":0,"column":0,"content":{"kind":"text","text":"Заголовок"},"formatIndex":result["result"]["formatIds"]["header"]}
    ]});
    let reviewed = edit(root, "metadata.spreadsheet_preview", &insert, false, true);
    insert["outputSnapshot"] = reviewed["result"]["outputSnapshot"].clone();
    edit(root, "metadata.spreadsheet_apply", &insert, true, true);
    let cells = read(
        root,
        json!({"schemaVersion":1,"objectId":id,"view":"cells"}),
        true,
    );
    assert_eq!(
        cells["result"]["items"][0]["cell"]["format"],
        result["result"]["formatIds"]["header"]
    );
}

#[test]
fn spreadsheet_geometry_tools_create_scoped_column_sets_and_rows_from_blank() {
    let (dir, _) = fixture();
    let root = &dir.0;
    let mut create_request = json!({"schemaVersion":1,"spec":{"name":"GeometryAI","rows":10,"columns":8,"language":"ru"}});
    let preview = edit(
        root,
        "metadata.spreadsheet_create_preview",
        &create_request,
        false,
        true,
    );
    create_request["prepared"] = preview["result"]["prepared"].clone();
    edit(
        root,
        "metadata.spreadsheet_create_apply",
        &create_request,
        true,
        true,
    );
    let id = "common-template:GeometryAI";
    let overview = read(
        root,
        json!({"schemaVersion":1,"objectId":id,"view":"overview"}),
        true,
    );
    assert_eq!(overview["result"]["geometryWritable"], true);
    let before = property_sample::files(&root.join("src"));
    let mut req = json!({"schemaVersion":1,"objectId":id,"snapshot":overview["result"]["snapshot"],"operation":"configureGeometry","geometry":{
        "defaultFormat":1,"columnSets":[{"target":"main","columns":[{"index":0,"formatIndex":1}]},{"target":{"create":"detail"},"size":3,"columns":[{"index":0,"formatIndex":1},{"index":4,"formatIndex":1}]}],
        "rows":[{"row":2,"scope":{"key":"detail"}},{"row":3,"scope":{"key":"detail"}}]
    }});
    let plan = edit(root, "metadata.spreadsheet_preview", &req, false, true);
    assert_eq!(property_sample::files(&root.join("src")), before);
    let detail = plan["result"]["columnSetIds"]["detail"].clone();
    assert_eq!(detail.as_str().unwrap().len(), 36);
    req["outputSnapshot"] = plan["result"]["outputSnapshot"].clone();
    edit(root, "metadata.spreadsheet_apply", &req, false, false);
    assert_eq!(property_sample::files(&root.join("src")), before);
    let mut wrong = req.clone();
    wrong["geometry"]["rows"][0]["row"] = json!(4);
    edit(root, "metadata.spreadsheet_apply", &wrong, true, false);
    assert_eq!(property_sample::files(&root.join("src")), before);
    let applied = edit(root, "metadata.spreadsheet_apply", &req, true, true);
    assert_eq!(
        applied["result"]["resultSnapshot"],
        plan["result"]["resultSnapshot"]
    );
    let columns = read(
        root,
        json!({"schemaVersion":1,"objectId":id,"view":"columns"}),
        true,
    );
    assert!(
        columns["result"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["id"] == detail && r["size"] == 3)
    );
    let rows = read(
        root,
        json!({"schemaVersion":1,"objectId":id,"view":"rows"}),
        true,
    );
    assert_eq!(
        rows["result"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|r| r["columnsId"] == detail)
            .count(),
        2
    );
    let current = applied["result"]["resultSnapshot"].clone();
    let insert = json!({"schemaVersion":1,"objectId":id,"snapshot":current,"operation":"insertCells","cells":[{"row":2,"column":3,"content":{"kind":"text","text":"outside"}}]});
    edit(root, "metadata.spreadsheet_preview", &insert, false, false);
    let noop = json!({"schemaVersion":1,"objectId":id,"snapshot":current,"operation":"configureGeometry","geometry":{"columnSets":[],"rows":[{"row":2,"scope":{"existing":detail}}]}});
    let plan = edit(root, "metadata.spreadsheet_preview", &noop, false, true);
    assert_eq!(plan["result"]["changed"], false);
}

#[test]
fn spreadsheet_regions_tools_preserve_covered_style_only_cells_and_named_areas() {
    let (dir, _) = fixture();
    let root = &dir.0;
    let mut create_request = json!({"schemaVersion":1,"spec":{"name":"RegionsAI","rows":10,"columns":8,"language":"ru"}});
    let plan = edit(
        root,
        "metadata.spreadsheet_create_preview",
        &create_request,
        false,
        true,
    );
    create_request["prepared"] = plan["result"]["prepared"].clone();
    edit(
        root,
        "metadata.spreadsheet_create_apply",
        &create_request,
        true,
        true,
    );
    let id = "common-template:RegionsAI";
    let overview = read(
        root,
        json!({"schemaVersion":1,"objectId":id,"view":"overview"}),
        true,
    );
    assert_eq!(overview["result"]["regionsWritable"], true);
    let mut cells = json!({"schemaVersion":1,"objectId":id,"snapshot":overview["result"]["snapshot"],"operation":"insertCells","cells":[
       {"row":0,"column":0,"content":{"kind":"text","text":"Заголовок"}},
       {"row":0,"column":1,"content":{"kind":"styleOnly"},"patch":{"backColor":"#DCEBFA"}},
       {"row":1,"column":0,"content":{"kind":"parameter","name":"Товар"}}
    ]});
    let plan = edit(root, "metadata.spreadsheet_preview", &cells, false, true);
    cells["outputSnapshot"] = plan["result"]["outputSnapshot"].clone();
    let applied = edit(root, "metadata.spreadsheet_apply", &cells, true, true);
    let snapshot = applied["result"]["resultSnapshot"].clone();
    let mut req = json!({"schemaVersion":1,"objectId":id,"snapshot":snapshot,"operation":"editRegions","regions":{
       "areas":[{"name":"Шапка","kind":"Rows","beginRow":0,"endRow":0,"beginColumn":-1,"endColumn":-1}],
       "merges":[{"row":0,"column":0,"endRow":0,"endColumn":2}],"removeAreas":[],"unmerge":[]}});
    let before = property_sample::files(&root.join("src"));
    let plan = edit(root, "metadata.spreadsheet_preview", &req, false, true);
    assert_eq!(property_sample::files(&root.join("src")), before);
    req["outputSnapshot"] = plan["result"]["outputSnapshot"].clone();
    edit(root, "metadata.spreadsheet_apply", &req, false, false);
    let mut forged = req.clone();
    forged["regions"]["merges"][0]["endColumn"] = json!(3);
    edit(root, "metadata.spreadsheet_apply", &forged, true, false);
    assert_eq!(property_sample::files(&root.join("src")), before);
    let applied = edit(root, "metadata.spreadsheet_apply", &req, true, true);
    assert_eq!(
        applied["result"]["resultSnapshot"],
        plan["result"]["resultSnapshot"]
    );
    let overview = read(
        root,
        json!({"schemaVersion":1,"objectId":id,"view":"overview"}),
        true,
    );
    assert_eq!(overview["result"]["cellCount"], 3);
    assert_eq!(overview["result"]["mergeCount"], 1);
    assert_eq!(overview["result"]["areaCount"], 1);
    let mut inverse = json!({"schemaVersion":1,"objectId":id,"snapshot":overview["result"]["snapshot"],"operation":"editRegions","regions":{
        "areas":[],"merges":[],"removeAreas":["Шапка"],"unmerge":req["regions"]["merges"]}});
    let plan = edit(root, "metadata.spreadsheet_preview", &inverse, false, true);
    inverse["outputSnapshot"] = plan["result"]["outputSnapshot"].clone();
    edit(root, "metadata.spreadsheet_apply", &inverse, true, true);
    let final_read = read(
        root,
        json!({"schemaVersion":1,"objectId":id,"view":"overview"}),
        true,
    );
    assert_eq!(final_read["result"]["cellCount"], 3);
    assert_eq!(final_read["result"]["areaCount"], 0);
    assert_eq!(final_read["result"]["mergeCount"], 0);
}

#[test]
fn spreadsheet_drawings_tools_define_placeholder_and_parameter_drawing() {
    let (dir, _) = fixture();
    let root = &dir.0;
    let mut create_request = json!({"schemaVersion":1,"spec":{"name":"DrawingsAI","rows":10,"columns":8,"language":"ru"}});
    let plan = edit(
        root,
        "metadata.spreadsheet_create_preview",
        &create_request,
        false,
        true,
    );
    create_request["prepared"] = plan["result"]["prepared"].clone();
    edit(
        root,
        "metadata.spreadsheet_create_apply",
        &create_request,
        true,
        true,
    );
    let id = "common-template:DrawingsAI";
    let overview = read(
        root,
        json!({"schemaVersion":1,"objectId":id,"view":"overview"}),
        true,
    );
    assert_eq!(overview["result"]["drawingsWritable"], true);
    let mut styles = json!({"schemaVersion":1,"objectId":id,"snapshot":overview["result"]["snapshot"],"operation":"defineStyles","styles":{"fonts":[],"lines":[],"formats":[{"key":"param","spec":{"fillType":"Parameter"}}]}});
    let p = edit(root, "metadata.spreadsheet_preview", &styles, false, true);
    styles["outputSnapshot"] = p["result"]["outputSnapshot"].clone();
    let a = edit(root, "metadata.spreadsheet_apply", &styles, true, true);
    let format = a["result"]["formatIds"]["param"].clone();
    let snapshot = a["result"]["resultSnapshot"].clone();
    let mut req = json!({"schemaVersion":1,"objectId":id,"snapshot":snapshot,"operation":"defineDrawings","drawings":{
       "pictures":[{"key":"empty","spec":{"kind":"empty"}},{"key":"png","spec":{"kind":"png","base64":"iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAIAAAD91JpzAAAAFElEQVR4nGP4z8DAAMIM////ZwAAHu8E/KPItPcAAAAASUVORK5CYII="}}],
       "drawings":[{"key":"one","kind":"Picture","formatIndex":1,"beginRow":1,"beginRowOffset":0,"endRow":3,"endRowOffset":0,"beginColumn":1,"beginColumnOffset":0,"endColumn":3,"endColumnOffset":0,"autoSize":false,"pictureSize":"Proportionally","picture":{"key":"empty"},"names":["Печать"]},
       {"key":"two","kind":"Text","formatIndex":format,"beginRow":4,"beginRowOffset":0,"endRow":5,"endRowOffset":0,"beginColumn":1,"beginColumnOffset":0,"endColumn":3,"endColumnOffset":0,"autoSize":false,"pictureSize":"Stretch","parameter":"ФИО","names":[]}]
    }});
    let before = property_sample::files(&root.join("src"));
    let plan = edit(root, "metadata.spreadsheet_preview", &req, false, true);
    assert_eq!(property_sample::files(&root.join("src")), before);
    assert_eq!(plan["result"]["addedDrawings"], 2);
    assert_eq!(plan["result"]["addedPictures"], 2);
    req["outputSnapshot"] = plan["result"]["outputSnapshot"].clone();
    edit(root, "metadata.spreadsheet_apply", &req, false, false);
    let mut forged = req.clone();
    forged["drawings"]["drawings"][0]["endRow"] = json!(4);
    edit(root, "metadata.spreadsheet_apply", &forged, true, false);
    assert_eq!(property_sample::files(&root.join("src")), before);
    edit(root, "metadata.spreadsheet_apply", &req, true, true);
    let pictures = read(
        root,
        json!({"schemaVersion":1,"objectId":id,"view":"pictures"}),
        true,
    );
    assert_eq!(pictures["result"]["items"][0]["placeholder"], true);
    assert_eq!(pictures["result"]["items"][1]["available"], true);
    let drawings = read(
        root,
        json!({"schemaVersion":1,"objectId":id,"view":"drawings"}),
        true,
    );
    assert_eq!(drawings["result"]["items"][0]["names"], json!(["Печать"]));
    assert_eq!(drawings["result"]["items"][1]["valueKind"], "emptyString");
    assert_eq!(drawings["result"]["items"][1]["parameter"], "ФИО");
}

#[test]
fn spreadsheet_references_tools_match_bsl_syntax_without_writing_source() {
    let (dir, body) = fixture();
    let root = &dir.0;
    let module = root.join("src/Ext/ManagedApplicationModule.bsl");
    fs::create_dir_all(module.parent().unwrap()).unwrap();
    let source = "\u{feff}A = ПолучитьОбщийМакет(\"AIPrint\").ПолучитьОбласть(\"Шапка\");\r\nB = Другой.ПолучитьОбласть(\"Шапка\");\r\nC = ПолучитьОбщийМакет(\"Чужой\").ПолучитьОбласть(\"Шапка\");\r\n// Макет.ПолучитьОбласть(\"Шапка\");\r\nD = ПолучитьОбщийМакет(\"AIPrint\").ПолучитьОбласть(\"Шапка\").Параметры.Сумма;\r\n";
    fs::write(&module, source).unwrap();
    fs::write(
        module.with_file_name("UnrelatedModule.bsl"),
        "A = Макет.ПолучитьОбласть(\"Шапка\");",
    )
    .unwrap();
    let original = fs::read(&body).unwrap();
    let overview = read(
        root,
        json!({"schemaVersion":1,"objectId":ID,"view":"overview"}),
        true,
    );
    let snapshot = overview["result"]["snapshot"].clone();
    let mut request = json!({"schemaVersion":1,"objectId":ID,"view":"references","query":"area:Шапка","snapshot":snapshot,"limit":2});
    let result = read(root, request.clone(), true);
    let page = &result["result"];
    assert_eq!(page["total"], 3);
    assert_eq!(page["scanComplete"], true);
    assert_eq!(page["dynamicReferencesUnknown"], true);
    assert_eq!(page["scanScope"], "modulesMentioningTemplate");
    assert_eq!(page["items"][0]["confidence"], "explicitTemplate");
    assert_eq!(page["items"][0]["line"], 0);
    assert_eq!(
        page["items"][0]["relativePath"],
        "Ext/ManagedApplicationModule.bsl"
    );
    assert_eq!(page["items"][1]["confidence"], "candidate");
    assert_eq!(page["nextOffset"], 2);
    request["offset"] = json!(2);
    let result = read(root, request.clone(), true);
    assert_eq!(result["result"]["items"][0]["line"], 4);
    assert!(result["result"]["nextOffset"].is_null());
    request["offset"] = json!(0);
    request["query"] = json!("parameter:Сумма");
    let result = read(root, request.clone(), true);
    assert_eq!(result["result"]["total"], 1);
    assert_eq!(
        result["result"]["items"][0]["confidence"],
        "explicitTemplate"
    );
    fs::write(module.with_file_name("ProtectedModule.bin"), b"protected").unwrap();
    request["query"] = json!("area:Шапка");
    let incomplete = read(root, request.clone(), true);
    assert_eq!(incomplete["result"]["scanComplete"], false);
    assert_eq!(incomplete["result"]["skippedModules"], 1);
    request["query"] = json!("area:НеСуществует");
    read(root, request.clone(), false);
    request["query"] = json!("area:Шапка");
    request["snapshot"] = json!("0".repeat(64));
    read(root, request, false);
    assert_eq!(fs::read(&body).unwrap(), original);
    assert_eq!(fs::read_to_string(&module).unwrap(), source);
}

#[test]
fn spreadsheet_diagnostics_tools_report_exact_cells_without_writing() {
    let (dir, body) = fixture();
    let root = &dir.0;
    let normal = read(
        root,
        json!({"schemaVersion":1,"objectId":ID,"view":"overview"}),
        true,
    );
    assert!(normal["result"]["diagnosticItemSchema"].is_object());
    let normal_snapshot = normal["result"]["snapshot"].clone();
    let valid = read(
        root,
        json!({"schemaVersion":1,"objectId":ID,"view":"diagnostics","snapshot":normal_snapshot}),
        true,
    );
    assert_eq!(valid["result"]["errors"], 0);
    assert_eq!(valid["result"]["projectionOnly"], true);
    let broken = BODY.replacen("<f>1</f>", "<f>999</f>", 1);
    fs::write(&body, &broken).unwrap();
    let stale =
        json!({"schemaVersion":1,"objectId":ID,"view":"diagnostics","snapshot":normal_snapshot});
    read(root, stale, false);
    let result = read(
        root,
        json!({"schemaVersion":1,"objectId":ID,"view":"diagnostics"}),
        true,
    );
    let diagnostics = &result["result"];
    assert_eq!(diagnostics["errors"], 1, "{diagnostics}");
    assert_eq!(diagnostics["items"][0]["code"], "missingFormat");
    assert_eq!(diagnostics["items"][0]["location"]["row"], 0);
    assert_eq!(diagnostics["items"][0]["location"]["column"], 0);
    assert_eq!(diagnostics["items"][0]["subject"]["format"], 999);
    assert_eq!(fs::read_to_string(&body).unwrap(), broken);
    read(
        root,
        json!({"schemaVersion":1,"objectId":ID,"view":"diagnostics","query":"not allowed"}),
        false,
    );
}

#[test]
fn spreadsheet_compare_is_discoverable_and_paged_against_both_snapshots() {
    let (dir, _) = fixture();
    let root = &dir.0;
    let config = root.join("src/Configuration.xml");
    fs::write(
        &config,
        fs::read_to_string(&config).unwrap().replace(
            "</ChildObjects>",
            "<CommonTemplate>AIPrintAlt</CommonTemplate></ChildObjects>",
        ),
    )
    .unwrap();
    let descriptor = root.join("src/CommonTemplates/AIPrintAlt.xml");
    fs::write(
        &descriptor,
        fs::read_to_string(root.join("src/CommonTemplates/AIPrint.xml"))
            .unwrap()
            .replace("AIPrint", "AIPrintAlt")
            .replace(
                "22222222-2222-4222-8222-222222222222",
                "33333333-3333-4333-8333-333333333333",
            ),
    )
    .unwrap();
    let body = root.join("src/CommonTemplates/AIPrintAlt/Ext/Template.xml");
    fs::create_dir_all(body.parent().unwrap()).unwrap();
    fs::write(
        &body,
        BODY.replace("Товар", "Материал")
            .replace("Количество", "Объем")
            .replace("<id>1</id>", "<id>9</id>")
            .replace("<drawingID>1</drawingID>", "<drawingID>9</drawingID>")
            .replace(
                "<endRowOffset>0</endRowOffset>",
                "<endRowOffset>8</endRowOffset>",
            ),
    )
    .unwrap();
    let before = property_sample::files(root);
    let list = call(root, &["list"], None, true);
    let description = list["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|tool| tool["name"] == "metadata.spreadsheet_compare")
        .unwrap();
    assert_eq!(description["effect"], "read");
    assert_eq!(description["requiresAllowWrite"], false);
    let mut request = json!({"schemaVersion":1,"beforeObjectId":ID,"afterObjectId":"common-template:AIPrintAlt","view":"overview"});
    let invoke = |request: &Value, success| {
        call(
            root,
            &["call", "metadata.spreadsheet_compare"],
            Some(&json!({"request":request})),
            success,
        )
    };
    let overview = invoke(&request, true);
    let result = &overview["result"];
    assert_eq!(result["cellChanges"], 2);
    assert_eq!(result["rowChanges"], 0);
    assert_eq!(result["drawingChanges"], 1);
    assert_eq!(result["remappedDrawings"], 1);
    assert_eq!(result["pictureResourcesChanged"], false);
    assert_eq!(
        result["uncompared"],
        json!(["effectiveCellFormatting", "unprojectedXml"])
    );
    assert_eq!(result["projectionOnly"], true);
    request["view"] = json!("cells");
    request["beforeSnapshot"] = result["beforeSnapshot"].clone();
    request["afterSnapshot"] = result["afterSnapshot"].clone();
    request["limit"] = json!(1);
    let first = invoke(&request, true);
    assert_eq!(first["result"]["items"][0]["column"], 0);
    assert_eq!(first["result"]["items"][0]["contentChanged"], true);
    assert_eq!(first["result"]["items"][0]["formatChanged"], false);
    request["offset"] = first["result"]["nextOffset"].clone();
    let next = invoke(&request, true);
    assert_eq!(next["result"]["items"][0]["column"], 1);
    assert!(next["result"]["nextOffset"].is_null());
    request["offset"] = json!(3);
    let past_end = invoke(&request, true);
    assert_eq!(past_end["result"]["items"], json!([]));
    request["view"] = json!("drawings");
    request["offset"] = json!(0);
    let drawing = invoke(&request, true);
    assert_eq!(
        drawing["result"]["items"][0],
        json!({"beforeId":1,"afterId":9,"kind":"changed","contentChanged":false,"geometryChanged":true,"formatChanged":false,"orderChanged":false,"resourceChanged":false})
    );
    request["offset"] = json!(1);
    assert_eq!(invoke(&request, true)["result"]["items"], json!([]));
    let mut missing = request.clone();
    missing.as_object_mut().unwrap().remove("afterSnapshot");
    invoke(&missing, false);
    assert_eq!(property_sample::files(root), before);
    fs::write(&body, BODY).unwrap();
    invoke(&request, false);
}

#[test]
fn spreadsheet_replace_preview_apply_is_literal_atomic_and_snapshot_bound() {
    let (dir, body) = fixture();
    let root = &dir.0;
    let original=BODY.replace("Товар</v8:content>","Товар товар</v8:content>").replace("Количество</v8:content>","ТОВАР</v8:content>")
        .replace("<font faceName","<format><fillType>Template</fillType></format><font faceName")
        .replace("<drawing>","<rowsItem><index>3</index><row><c><c><f>3</f><tl><v8:item><v8:lang>ru</v8:lang><v8:content>Товар [Параметр]</v8:content></v8:item></tl></c></c></row></rowsItem><drawing>");
    fs::write(&body, &original).unwrap();
    let before = property_sample::files(root);
    let info = read(
        root,
        json!({"schemaVersion":1,"objectId":ID,"view":"overview"}),
        true,
    );
    let branch = info["result"]["requestSchemas"]["preview"]["oneOf"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["properties"]["operation"]["const"] == "replaceText")
        .unwrap();
    assert!(branch["properties"]["replace"]["properties"]["range"].is_object());
    let mut req = json!({"schemaVersion":1,"objectId":ID,"snapshot":info["result"]["snapshot"],"operation":"replaceText","replace":{"query":"товар","replacement":"Материал &","language":"ru","caseSensitive":false}});
    let result = edit(root, "metadata.spreadsheet_preview", &req, false, true);
    let plan = &result["result"];
    assert_eq!(plan["matchedCells"], 3);
    assert_eq!(plan["occurrences"], 4);
    assert_eq!(plan["skippedCells"], 1);
    assert_eq!(plan["skippedOccurrences"], 1);
    assert_eq!(plan["cells"].as_array().unwrap().len(), 2);
    assert_eq!(plan["cells"][0]["before"], "Товар товар");
    assert_eq!(plan["cells"][0]["after"], "Материал & Материал &");
    assert_eq!(property_sample::files(root), before);
    req["outputSnapshot"] = plan["outputSnapshot"].clone();
    edit(root, "metadata.spreadsheet_apply", &req, false, false);
    let mut wrong = req.clone();
    wrong["replace"]["replacement"] = json!("Другое");
    edit(root, "metadata.spreadsheet_apply", &wrong, true, false);
    let without_lock = || {
        property_sample::files(root)
            .into_iter()
            .filter(|(path, _)| path != Path::new(".eska/metadata/write.lock"))
            .collect::<Vec<_>>()
    };
    assert_eq!(without_lock(), before);
    let applied = edit(root, "metadata.spreadsheet_apply", &req, true, true);
    assert_eq!(applied["result"]["resultSnapshot"], plan["resultSnapshot"]);
    let expected = original
        .replace(
            "Товар товар</v8:content>",
            "Материал &amp; Материал &amp;</v8:content>",
        )
        .replace("ТОВАР</v8:content>", "Материал &amp;</v8:content>");
    assert_eq!(fs::read_to_string(&body).unwrap(), expected);
    // All unrelated source files stay byte-identical.
    let source_record = |(p, _): &(std::path::PathBuf, Vec<u8>)| {
        p.starts_with("src") || p == Path::new("eska.toml")
    };
    let mut actual: std::collections::BTreeMap<_, _> = property_sample::files(root)
        .into_iter()
        .filter(source_record)
        .collect();
    let mut expected_files: std::collections::BTreeMap<_, _> =
        before.into_iter().filter(source_record).collect();
    let changed_keys: Vec<_> = actual
        .keys()
        .filter(|k| actual[*k] != expected_files[*k])
        .cloned()
        .collect();
    assert_eq!(changed_keys.len(), 1);
    let key = &changed_keys[0];
    actual.remove(key);
    expected_files.remove(key);
    assert_eq!(actual, expected_files);
    edit(root, "metadata.spreadsheet_apply", &req, true, false);
    let info = read(
        root,
        json!({"schemaVersion":1,"objectId":ID,"view":"overview"}),
        true,
    );
    let only_one = json!({"schemaVersion":1,"objectId":ID,"snapshot":info["result"]["snapshot"],"operation":"replaceText","replace":{"query":"Материал","replacement":"","language":"ru","caseSensitive":true,"range":{"row":0,"column":1,"endRow":0,"endColumn":1}}});
    let preview = edit(root, "metadata.spreadsheet_preview", &only_one, false, true);
    assert_eq!(preview["result"]["cells"].as_array().unwrap().len(), 1);
    assert_eq!(preview["result"]["cells"][0]["column"], 1);
    assert_eq!(fs::read_to_string(&body).unwrap(), expected);
}

#[test]
fn spreadsheet_paint_preview_and_apply_preserves_parameter_and_number_format() {
    let (dir, body) = fixture();
    let root = &dir.0;
    let before = property_sample::files(root);
    let info = read(
        root,
        json!({"schemaVersion":1,"objectId":ID,"view":"overview"}),
        true,
    );
    let mut req = json!({"schemaVersion":1,"objectId":ID,"snapshot":info["result"]["snapshot"],"operation":"paintFormat","paint":{"sourceRow":0,"sourceColumn":0,"range":{"row":0,"column":1,"endRow":0,"endColumn":2}}});
    let result = edit(root, "metadata.spreadsheet_preview", &req, false, true);
    let plan = &result["result"];
    assert_eq!(plan["sourceFormat"], 1);
    assert_eq!(plan["cells"].as_array().unwrap().len(), 1);
    assert_eq!(plan["unchangedCells"], 1);
    assert_eq!(plan["addedFormats"], 1);
    assert_eq!(property_sample::files(root), before);
    req["outputSnapshot"] = plan["outputSnapshot"].clone();
    edit(root, "metadata.spreadsheet_apply", &req, false, false);
    let mut wrong = req.clone();
    wrong["paint"]["range"]["endColumn"] = json!(1);
    edit(root, "metadata.spreadsheet_apply", &wrong, true, false);
    let applied = edit(root, "metadata.spreadsheet_apply", &req, true, true);
    assert_eq!(applied["result"]["resultSnapshot"], plan["resultSnapshot"]);
    let output = fs::read_to_string(&body).unwrap();
    assert!(output.contains(
        "<f>3</f><parameter>Сумма</parameter><detailParameter>Контрагент</detailParameter>"
    ));
    assert!(output.contains("<v8:content>ЧЦ=15; ЧДЦ=2</v8:content>"));
    assert!(output.contains("<format><fillType>Parameter</fillType><format><v8:item><v8:lang>ru</v8:lang><v8:content>ЧЦ=15; ЧДЦ=2</v8:content></v8:item></format></format>"));
    edit(root, "metadata.spreadsheet_apply", &req, true, false);
}

#[test]
fn spreadsheet_rename_layout_reviews_bsl_impact_and_never_writes_code() {
    let (dir, body) = fixture();
    let root = &dir.0;
    let original=BODY.replace("<id>1</id>","<id>1</id><formatIndex>2</formatIndex>").replace("<font faceName", "<format><fillType>Template</fillType></format><font faceName").replace("<drawing>","<rowsItem><index>2</index><row><c><c><f>3</f><tl><v8:item><v8:lang>ru</v8:lang><v8:content>[Сумма] [Сумма]</v8:content></v8:item></tl></c></c></row></rowsItem><drawing>");
    fs::write(&body, &original).unwrap();
    let module = root.join("src/Ext/ManagedApplicationModule.bsl");
    fs::create_dir_all(module.parent().unwrap()).unwrap();
    let source = "X=ПолучитьОбщийМакет(\"AIPrint\").ПолучитьОбласть(\"Шапка\").Параметры.Сумма;\n";
    fs::write(&module, source).unwrap();
    let initial = read(
        root,
        json!({"schemaVersion":1,"objectId":ID,"view":"overview"}),
        true,
    );
    let snapshot = initial["result"]["snapshot"].clone();
    let impact = read(
        root,
        json!({"schemaVersion":1,"objectId":ID,"view":"references","query":"parameter:Сумма","snapshot":snapshot}),
        true,
    );
    assert_eq!(impact["result"]["total"], 1);
    assert_eq!(impact["result"]["dynamicReferencesUnknown"], true);
    let mut req = json!({"schemaVersion":1,"objectId":ID,"snapshot":snapshot,"operation":"renameLayout","rename":{"kind":"parameter","from":"Сумма","to":"Стоимость","acknowledgeCodeUnchanged":false}});
    edit(root, "metadata.spreadsheet_preview", &req, false, false);
    req["rename"]["acknowledgeCodeUnchanged"] = json!(true);
    let plan = edit(root, "metadata.spreadsheet_preview", &req, false, true);
    let result = &plan["result"];
    assert_eq!(result["total"], 4);
    assert_eq!(result["codeUnchanged"], true);
    assert_eq!(result["occurrences"].as_array().unwrap().len(), 3);
    assert_eq!(fs::read_to_string(&body).unwrap(), original);
    assert_eq!(fs::read_to_string(&module).unwrap(), source);
    req["outputSnapshot"] = result["outputSnapshot"].clone();
    edit(root, "metadata.spreadsheet_apply", &req, false, false);
    let mut wrong = req.clone();
    wrong["rename"]["to"] = json!("Другое");
    edit(root, "metadata.spreadsheet_apply", &wrong, true, false);
    let applied = edit(root, "metadata.spreadsheet_apply", &req, true, true);
    assert_eq!(
        applied["result"]["resultSnapshot"],
        result["resultSnapshot"]
    );
    assert_eq!(
        fs::read_to_string(&body).unwrap(),
        original
            .replace(
                "<parameter>Сумма</parameter>",
                "<parameter>Стоимость</parameter>"
            )
            .replace("[Сумма] [Сумма]", "[Стоимость] [Стоимость]")
    );
    assert_eq!(fs::read_to_string(&module).unwrap(), source);
    edit(root, "metadata.spreadsheet_apply", &req, true, false);
}

fn assert_live_copy_schema(overview: &Value) {
    // Static catalogue stays compact; live nested schemas retain exact requirements.
    for (op, field, keys) in [
        (
            "defineStyles",
            "styles",
            json!(["fonts", "lines", "formats"]),
        ),
        (
            "configureGeometry",
            "geometry",
            json!(["columnSets", "rows"]),
        ),
        (
            "editRegions",
            "regions",
            json!(["areas", "merges", "removeAreas", "unmerge"]),
        ),
        (
            "defineDrawings",
            "drawings",
            json!(["pictures", "drawings"]),
        ),
    ] {
        let live = overview["result"]["requestSchemas"]["preview"]["oneOf"]
            .as_array()
            .unwrap()
            .iter()
            .find(|b| b["properties"]["operation"]["const"] == op)
            .unwrap();
        assert_eq!(live["properties"][field]["required"], keys);
    }
    let branch = overview["result"]["requestSchemas"]["preview"]["oneOf"]
        .as_array()
        .unwrap()
        .iter()
        .find(|b| b["properties"]["operation"]["const"] == "copyRange")
        .unwrap();
    assert_eq!(branch["properties"]["copy"]["additionalProperties"], false);
    assert_eq!(
        branch["properties"]["copy"]["properties"]["source"]["additionalProperties"],
        false
    );
}

#[test]
fn spreadsheet_copy_range_preserves_typed_cells_merges_and_requires_review() {
    let (dir, _) = fixture();
    let root = &dir.0;
    let mut create =
        json!({"schemaVersion":1,"spec":{"name":"CopyAI","rows":10,"columns":8,"language":"ru"}});
    let p = edit(
        root,
        "metadata.spreadsheet_create_preview",
        &create,
        false,
        true,
    );
    create["prepared"] = p["result"]["prepared"].clone();
    edit(
        root,
        "metadata.spreadsheet_create_apply",
        &create,
        true,
        true,
    );
    let id = "common-template:CopyAI";
    let overview = read(
        root,
        json!({"schemaVersion":1,"objectId":id,"view":"overview"}),
        true,
    );
    assert_live_copy_schema(&overview);
    let mut insert = json!({"schemaVersion":1,"objectId":id,"snapshot":overview["result"]["snapshot"],"operation":"insertCells","cells":[{"row":0,"column":0,"content":{"kind":"text","text":"Заголовок"}},{"row":0,"column":2,"content":{"kind":"parameter","name":"Товар","detailParameter":"Номенклатура"}},{"row":0,"column":3,"content":{"kind":"template","text":"Счёт [Номер]"}},{"row":0,"column":4,"content":{"kind":"styleOnly"},"patch":{"backColor":"#DCEBFA"}}]});
    let p = edit(root, "metadata.spreadsheet_preview", &insert, false, true);
    insert["outputSnapshot"] = p["result"]["outputSnapshot"].clone();
    let a = edit(root, "metadata.spreadsheet_apply", &insert, true, true);
    let mut merge = json!({"schemaVersion":1,"objectId":id,"snapshot":a["result"]["resultSnapshot"],"operation":"editRegions","regions":{"areas":[],"merges":[{"row":0,"column":0,"endRow":0,"endColumn":1}],"removeAreas":[],"unmerge":[]}});
    let p = edit(root, "metadata.spreadsheet_preview", &merge, false, true);
    merge["outputSnapshot"] = p["result"]["outputSnapshot"].clone();
    let a = edit(root, "metadata.spreadsheet_apply", &merge, true, true);
    let before = property_sample::files(&root.join("src"));
    let mut req = json!({"schemaVersion":1,"objectId":id,"snapshot":a["result"]["resultSnapshot"],"operation":"copyRange","copy":{"source":{"row":0,"column":0,"endRow":0,"endColumn":4},"destination":{"row":4,"column":0}}});
    let plan = edit(root, "metadata.spreadsheet_preview", &req, false, true);
    assert_eq!(plan["result"]["cells"].as_array().unwrap().len(), 4);
    assert_eq!(
        plan["result"]["merges"],
        json!([{"row":4,"column":0,"endRow":4,"endColumn":1}])
    );
    assert_eq!(property_sample::files(&root.join("src")), before);
    req["outputSnapshot"] = plan["result"]["outputSnapshot"].clone();
    edit(root, "metadata.spreadsheet_apply", &req, false, false);
    let mut wrong = req.clone();
    wrong["copy"]["destination"]["row"] = json!(5);
    edit(root, "metadata.spreadsheet_apply", &wrong, true, false);
    assert_eq!(property_sample::files(&root.join("src")), before);
    let a = edit(root, "metadata.spreadsheet_apply", &req, true, true);
    assert_eq!(
        a["result"]["resultSnapshot"],
        plan["result"]["resultSnapshot"]
    );
    let cells = read(
        root,
        json!({"schemaVersion":1,"objectId":id,"view":"cells","snapshot":a["result"]["resultSnapshot"]}),
        true,
    );
    assert_eq!(cells["result"]["total"], 8);
    assert_eq!(
        cells["result"]["items"][5]["cell"]["detailParameter"],
        "Номенклатура"
    );
    assert_eq!(
        cells["result"]["items"][6]["cell"]["texts"]["ru"],
        "Счёт [Номер]"
    );
    assert_eq!(
        cells["result"]["items"][3]["cell"]["format"],
        cells["result"]["items"][7]["cell"]["format"]
    );
    edit(root, "metadata.spreadsheet_apply", &req, true, false);
    req["snapshot"] = a["result"]["resultSnapshot"].clone();
    req.as_object_mut().unwrap().remove("outputSnapshot");
    edit(root, "metadata.spreadsheet_preview", &req, false, false);
}
