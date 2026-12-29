//! Document register links must agree across both inspection commands and the IDE.
use super::{Client, TestDir, Value, context, descriptor, json, property, read_sheet};
use crate::backend::project::metadata_edit::snapshot;
use std::{
    fs,
    io::Write,
    process::{Command, Stdio},
};

const ID: &str = "document:Sale";
const STOCK: &str = "<r:Item t:type='r:MDObjectRef'>AccumulationRegister.Stock</r:Item>";

fn sample(properties: &str, extra: &str) -> TestDir {
    let dir = TestDir::new();
    fs::write(
        dir.0.join("eska.toml"),
        "[project]\ntype='configuration'\n[build]\nplatform_version='8.3.27.2342'\n",
    )
    .unwrap();
    let declarations = format!(
        "<Document>Sale</Document><AccumulationRegister>Stock</AccumulationRegister>{extra}"
    );
    let synonym = "<Synonym><v:item><v:lang>ru</v:lang><v:content>Остатки</v:content></v:item>
        <v:item><v:lang>en</v:lang><v:content>Stock levels</v:content></v:item></Synonym>";
    for (path, xml) in [
        (
            "Configuration.xml",
            descriptor("Configuration", "Sample", "", &declarations),
        ),
        (
            "Documents/Sale.xml",
            descriptor("Document", "Sale", properties, ""),
        ),
        (
            "AccumulationRegisters/Stock.xml",
            descriptor("AccumulationRegister", "Stock", synonym, ""),
        ),
    ] {
        let path = dir.0.join("src").join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(
            path,
            xml.replacen("<MetaDataObject ", "<MetaDataObject version='2.20' ", 1),
        )
        .unwrap();
    }
    dir
}

fn inspect(dir: &TestDir, locale: &str, tool: bool) -> Value {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_eska"));
    cmd.current_dir(&dir.0).args(["--lang", locale]);
    let output = if tool {
        let mut child = cmd
            .args(["tools", "call", "metadata.inspect"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        write!(child.stdin.take().unwrap(), "{}", json!({"objectId":ID})).unwrap();
        child.wait_with_output().unwrap()
    } else {
        cmd.args(["metadata", "inspect", "--object", ID])
            .output()
            .unwrap()
    };
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&output.stderr), "");
    let mut reply: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(reply["schema_version"], 1);
    reply["result"].take()
}

#[test]
fn exact_rows_editor_and_reveal_in_both_locales() {
    let records = format!("<RegisterRecords xmlns:a='http://v8.1c.ru/8.3/xcf/readable'>
        <a:Item t:type='r:MDObjectRef'>InformationRegister.Absent</a:Item>{STOCK}</RegisterRecords>");
    let dir = sample(&records, "");
    let xml = fs::read_to_string(dir.0.join("src/Documents/Sale.xml")).unwrap();
    let before = super::super::bytes(&dir.0);
    let mut previous = None;
    for locale in ["ru-RU", "en-US"] {
        let result = inspect(&dir, locale, false);
        assert_eq!(inspect(&dir, locale, true), result);
        if let Some(previous) = previous {
            assert_eq!(previous, result);
        }
        let mut client = Client::new(locale);
        client.ok(
            "initialize",
            json!({"apiVersion":{"major":1,"minor":138},
            "client":{"name":"registers","version":"1"},"locale":locale,"allowPropertyEdits":true}),
        );
        let open = client.open(&dir.0);
        let request = || context(&open, json!({"objectId":ID}));
        let sheet = client.ok("metadata/properties", request());
        let editing = client.ok("metadata/propertyEditing", request());
        let mut expected = context(&open, result["editing"].clone());
        expected["eventSequence"] = json!("0");
        assert_eq!(editing, expected);
        assert_eq!(editing["snapshot"], snapshot(&xml));
        let field = editing["fields"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["path"][0]["key"]["name"] == "RegisterRecords")
            .unwrap();
        assert_eq!(
            field["schema"],
            json!({"kind":"references","domain":"BasicRegister",
            "values":["InformationRegister.Absent","AccumulationRegister.Stock"]})
        );
        let list = property(&sheet, "RegisterRecords");
        assert_eq!(list, property(&result, "RegisterRecords"));
        let range: std::ops::Range<usize> = serde_json::from_value(list["range"].clone()).unwrap();
        assert_eq!(&xml[range], records);
        let rows = list["value"]["fields"].as_array().unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0]["presentation"]["status"], "missing");
        assert!(rows[0]["presentation"].get("target").is_none());
        assert_eq!(rows[1]["qualifiers"][0]["value"], "r:MDObjectRef");
        assert_eq!(rows[1]["value"]["text"], "AccumulationRegister.Stock");
        let target = "accumulation-register:Stock";
        assert_eq!(
            rows[1]["presentation"],
            json!({"kind":"reference","metadataKind":"accumulation-register",
            "status":"resolved","target":target,"caption":{"ru-RU":"Остатки","en-US":"Stock levels"},
            "category":{"ru-RU":"Регистр накопления","en-US":"Accumulation Register"}})
        );
        let reveal = client.ok(
            "metadata/reveal",
            context(&open, json!({"objectId":target})),
        );
        assert_eq!(
            reveal["ancestry"].as_array().unwrap().last().unwrap()["objectId"],
            target
        );
        client.finish();
        assert_eq!(super::super::bytes(&dir.0), before);
        previous = Some(result);
    }
}

#[test]
fn malformed_or_repeated_rows_cannot_fall_back_to_generic_typed_references() {
    let row = format!("<RegisterRecords>{STOCK}</RegisterRecords>");
    let malformed = format!(
        "<RegisterRecords xmlns:f='urn:foreign'>
            <r:Item t:type='r:MDObjectRef'>Document.Sale</r:Item>
            <r:Item t:type='r:MDObjectRef'>AccumulationRegister.Stock.Dimension.Other</r:Item>
            <r:Item t:type='r:MDObjectRef'> AccumulationRegister.Stock </r:Item>
            <r:Item t:type='r:MDObjectRef' flag='1'>AccumulationRegister.Stock</r:Item>
            <r:Item t:type='f:MDObjectRef'>AccumulationRegister.Stock</r:Item>
            <r:Item t:type=' r:MDObjectRef '>AccumulationRegister.Stock</r:Item>
            <r:Item>AccumulationRegister.Stock</r:Item>
            <r:Item xmlns='http://v8.1c.ru/8.3/xcf/readable' t:type='MDObjectRef'>AccumulationRegister.Stock</r:Item>
            <f:Item t:type='r:MDObjectRef'>AccumulationRegister.Stock</f:Item>
            <r:Object t:type='r:MDObjectRef'>AccumulationRegister.Stock</r:Object>
            <Wrapper>{STOCK}</Wrapper>
        </RegisterRecords>"
    );
    for fields in [
        malformed,
        row.repeat(2),
        format!("<RegisterRecords>{STOCK}{STOCK}</RegisterRecords>"),
        format!("<Wrapper>{row}</Wrapper>"),
        format!("<RegisterRecords xmlns='urn:foreign'>{STOCK}</RegisterRecords>"),
        format!("<RegisterRecords custom='1'>{STOCK}</RegisterRecords>"),
        format!(
            "<RegisterRecords>{STOCK}{}</RegisterRecords>",
            "<r:Item/>".repeat(1024)
        ),
    ] {
        let dir = sample(&fields, "");
        let result = read_sheet(&dir, ID);
        for field in result["properties"].as_array().unwrap() {
            assert_raw(field);
        }
    }
}

fn assert_raw(field: &Value) {
    assert!(field.get("presentation").is_none(), "{field}");
    if let Some(children) = field["value"]["fields"].as_array() {
        for child in children {
            assert_raw(child);
        }
    }
}

#[test]
fn register_records_require_a_configuration_document_and_preserve_sequence_links() {
    let records = format!("<RegisterRecords>{STOCK}</RegisterRecords>");
    let dir = sample(
        &records,
        "<Catalog>Other</Catalog><Sequence>Events</Sequence>",
    );
    let src = dir.0.join("src");
    for (kind, name) in [("Catalog", "Other"), ("Sequence", "Events")] {
        let path = src.join(format!("{kind}s"));
        fs::create_dir(&path).unwrap();
        fs::write(
            path.join(format!("{name}.xml")),
            descriptor(kind, name, &records, ""),
        )
        .unwrap();
    }
    let wrong = read_sheet(&dir, "catalog:Other");
    assert_raw(property(&wrong, "RegisterRecords"));
    let sequence = read_sheet(&dir, "sequence:Events");
    assert_eq!(
        property(&sequence, "RegisterRecords")["value"]["fields"][0]["presentation"]["target"],
        "accumulation-register:Stock"
    );

    fs::write(dir.0.join("eska.toml"), "[project]\ntype='extension'\n").unwrap();
    let config = src.join("Configuration.xml");
    let xml = fs::read_to_string(&config).unwrap().replace(
        "</Properties>",
        "<ConfigurationExtensionPurpose>Patch</ConfigurationExtensionPurpose></Properties>",
    );
    fs::write(config, xml).unwrap();
    assert_raw(property(&read_sheet(&dir, ID), "RegisterRecords"));
}

#[test]
fn ambiguous_rows_declarations_and_stale_sources_are_not_navigable() {
    let records = format!(
        "<RegisterRecords>{STOCK}
        <r:Item t:type='r:MDObjectRef'>InformationRegister.Σ</r:Item>
        <r:Item t:type='r:MDObjectRef'>AccountingRegister.Σ</r:Item>
        <r:Item t:type='r:MDObjectRef'>AccountingRegister.ς</r:Item>
    </RegisterRecords>"
    );
    let dir = sample(
        &records,
        "<InformationRegister>Σ</InformationRegister><InformationRegister>ς</InformationRegister>",
    );
    let src = dir.0.join("src");
    fs::create_dir(src.join("InformationRegisters")).unwrap();
    fs::write(
        src.join("InformationRegisters/Σ.xml"),
        descriptor("InformationRegister", "Σ", "", ""),
    )
    .unwrap();
    let mut client = Client::new("en-US");
    client.initialize("en-US");
    let open = client.open(&dir.0);
    let request = || context(&open, json!({"objectId":ID}));
    let first = client.ok("metadata/properties", request());
    let rows = &property(&first, "RegisterRecords")["value"]["fields"];
    assert_eq!(
        rows[0]["presentation"]["target"],
        "accumulation-register:Stock"
    );
    assert_eq!(rows[1]["presentation"]["status"], "unavailable");
    assert!(rows[1]["presentation"].get("target").is_none());
    for index in [2, 3] {
        assert!(rows[index].get("presentation").is_none());
    }
    // The watcher has not invalidated this session yet.
    let stock = src.join("AccumulationRegisters/Stock.xml");
    let original = fs::read(&stock).unwrap();
    fs::write(&stock, descriptor("AccumulationRegister", "Other", "", "")).unwrap();
    let stale = client.ok("metadata/properties", request());
    let row = &property(&stale, "RegisterRecords")["value"]["fields"][0];
    assert_eq!(row["presentation"]["status"], "unavailable");
    assert!(row["presentation"].get("target").is_none());
    fs::write(stock, original).unwrap();
    let config = src.join("Configuration.xml");
    fs::write(
        &config,
        fs::read_to_string(&config)
            .unwrap()
            .replace("<AccumulationRegister>Stock</AccumulationRegister>", ""),
    )
    .unwrap();
    let stale = client.ok("metadata/properties", request());
    assert!(
        property(&stale, "RegisterRecords")["value"]["fields"][0]
            .get("presentation")
            .is_none()
    );
    client.finish();
}
