//! Journal and sequence document links must agree across both inspection commands and the IDE.
use super::{
    Client, TestDir, assert_raw, context, descriptor, inspect, json, property, read_sheet,
};
use crate::backend::project::metadata_edit::snapshot;
use std::fs;

const ID: &str = "document-journal:Log";
const MEMBER: &str = "<r:Item t:type='r:MDObjectRef'>Document.Order</r:Item>";

fn sample(owner: &str, properties: &str, extra: &str) -> TestDir {
    let dir = TestDir::new();
    fs::write(
        dir.0.join("eska.toml"),
        "[project]\ntype='configuration'\n[build]\nplatform_version='8.3.27.2342'\n",
    )
    .unwrap();
    let declarations = format!("<{owner}>Log</{owner}><Document>Order</Document>{extra}");
    let synonym = "<Synonym><v:item><v:lang>ru</v:lang><v:content>Заказ</v:content></v:item>
        <v:item><v:lang>en</v:lang><v:content>Order</v:content></v:item></Synonym>";
    let file = format!("{owner}s/Log.xml");
    for (path, xml) in [
        (
            "Configuration.xml",
            descriptor("Configuration", "Sample", "", &declarations),
        ),
        (file.as_str(), descriptor(owner, "Log", properties, "")),
        (
            "Documents/Order.xml",
            descriptor("Document", "Order", synonym, ""),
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

#[test]
fn exact_rows_editor_and_reveal_in_both_locales() {
    check_documents(
        "DocumentJournal",
        ID,
        "RegisteredDocuments",
        &json!({"ru-RU":"Регистрируемые документы","en-US":"Registered documents"}),
    );
    check_documents(
        "Sequence",
        "sequence:Log",
        "Documents",
        &json!({"ru-RU":"Документы, входящие в последовательность","en-US":"Documents"}),
    );
}

fn check_documents(owner: &str, id: &str, name: &str, caption: &super::Value) {
    let records = format!(
        "<{name} xmlns:a='http://v8.1c.ru/8.3/xcf/readable'>
        <a:Item t:type='r:MDObjectRef'>Document.Absent</a:Item>{MEMBER}</{name}>"
    );
    let dir = sample(owner, &records, "");
    let file = format!("{owner}s/Log.xml");
    let xml = fs::read_to_string(dir.0.join("src").join(&file)).unwrap();
    let before = super::super::bytes(&dir.0);
    let mut previous = None;
    for locale in ["ru-RU", "en-US"] {
        let result = inspect(&dir, id, locale, false);
        assert_eq!(inspect(&dir, id, locale, true), result);
        if let Some(previous) = previous {
            assert_eq!(previous, result);
        }
        let mut client = Client::new(locale);
        client.ok(
            "initialize",
            json!({"apiVersion":{"major":1,"minor":138},
            "client":{"name":"document-members","version":"1"},"locale":locale,"allowPropertyEdits":true}),
        );
        let open = client.open(&dir.0);
        let request = || context(&open, json!({"objectId":id}));
        let sheet = client.ok("metadata/properties", request());
        let editing = client.ok("metadata/propertyEditing", request());
        let mut expected = context(&open, result["editing"].clone());
        expected["eventSequence"] = json!("0");
        assert_eq!(editing, expected);
        assert_eq!(editing["snapshot"], snapshot(&xml));
        assert_eq!(editing["source"], json!({"encoding":"utf-8","value":file}));
        let field = editing["fields"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["path"][0]["key"]["name"] == name)
            .unwrap();
        assert_eq!(
            field["schema"],
            json!({"kind":"references","domain":"Document",
            "values":["Document.Absent","Document.Order"]})
        );
        let list = property(&sheet, name);
        assert_eq!(list, property(&result, name));
        assert_eq!(&list["caption"], caption);
        let range: std::ops::Range<usize> = serde_json::from_value(list["range"].clone()).unwrap();
        assert_eq!(&xml[range], records);
        let rows = list["value"]["fields"].as_array().unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0]["presentation"]["status"], "missing");
        assert!(rows[0]["presentation"].get("target").is_none());
        assert_eq!(rows[1]["qualifiers"][0]["value"], "r:MDObjectRef");
        assert_eq!(rows[1]["value"]["text"], "Document.Order");
        let target = "document:Order";
        assert_eq!(
            rows[1]["presentation"],
            json!({"kind":"reference","metadataKind":"document",
            "status":"resolved","target":target,"caption":{"ru-RU":"Заказ","en-US":"Order"},
            "category":{"ru-RU":"Документ","en-US":"Document"}})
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
    let row = format!("<RegisteredDocuments>{MEMBER}</RegisteredDocuments>");
    let malformed = format!(
        "<RegisteredDocuments xmlns:f='urn:foreign'>
            <r:Item t:type='r:MDObjectRef'>Catalog.Other</r:Item>
            <r:Item t:type='r:MDObjectRef'>Document.Order.Attribute.Other</r:Item>
            <r:Item t:type='r:MDObjectRef'> Document.Order </r:Item>
            <r:Item t:type='r:MDObjectRef' flag='1'>Document.Order</r:Item>
            <r:Item t:type='f:MDObjectRef'>Document.Order</r:Item>
            <r:Item t:type=' r:MDObjectRef '>Document.Order</r:Item>
            <r:Item>Document.Order</r:Item>
            <r:Item xmlns='http://v8.1c.ru/8.3/xcf/readable' t:type='MDObjectRef'>Document.Order</r:Item>
            <f:Item t:type='r:MDObjectRef'>Document.Order</f:Item>
            <r:Object t:type='r:MDObjectRef'>Document.Order</r:Object>
            <Wrapper>{MEMBER}</Wrapper>
        </RegisteredDocuments>"
    );
    for fields in [
        malformed,
        row.repeat(2),
        format!("<RegisteredDocuments>{MEMBER}{MEMBER}</RegisteredDocuments>"),
        format!("<Wrapper>{row}</Wrapper>"),
        format!("<RegisteredDocuments xmlns='urn:foreign'>{MEMBER}</RegisteredDocuments>"),
        format!("<RegisteredDocuments custom='1'>{MEMBER}</RegisteredDocuments>"),
        format!(
            "<RegisteredDocuments>{MEMBER}{}</RegisteredDocuments>",
            "<r:Item/>".repeat(1024)
        ),
    ] {
        for (owner, id, name) in [
            ("DocumentJournal", ID, "RegisteredDocuments"),
            ("Sequence", "sequence:Log", "Documents"),
        ] {
            let properties = fields.replace("RegisteredDocuments", name);
            let dir = sample(owner, &properties, "<Catalog>Other</Catalog>");
            fs::create_dir_all(dir.0.join("src/Catalogs")).unwrap();
            fs::write(
                dir.0.join("src/Catalogs/Other.xml"),
                descriptor("Catalog", "Other", "", ""),
            )
            .unwrap();
            let before = super::super::bytes(&dir.0);
            let result = read_sheet(&dir, id);
            for field in result["properties"].as_array().unwrap() {
                assert_raw(field);
            }
            assert_eq!(super::super::bytes(&dir.0), before);
        }
    }
}

#[test]
fn journal_members_require_a_configuration_journal_owner() {
    let records = format!("<RegisteredDocuments>{MEMBER}</RegisteredDocuments>");
    let dir = sample(
        "DocumentJournal",
        &records,
        "<Catalog>Other</Catalog><Document>Other</Document>",
    );
    let src = dir.0.join("src");
    for kind in ["Catalog", "Document"] {
        let folder = src.join(format!("{kind}s"));
        fs::create_dir_all(&folder).unwrap();
        fs::write(
            folder.join("Other.xml"),
            descriptor(kind, "Other", &records, ""),
        )
        .unwrap();
        let id = format!("{}:Other", kind.to_ascii_lowercase());
        assert_raw(property(&read_sheet(&dir, &id), "RegisteredDocuments"));
    }
    super::make_extension(&dir);
    let before = super::super::bytes(&dir.0);
    for locale in ["ru-RU", "en-US"] {
        let result = inspect(&dir, ID, locale, false);
        assert_eq!(inspect(&dir, ID, locale, true), result);
        assert_raw(property(&result, "RegisteredDocuments"));
    }
    assert_raw(property(&read_sheet(&dir, ID), "RegisteredDocuments"));
    assert_eq!(super::super::bytes(&dir.0), before);
}

#[test]
fn sequence_documents_cannot_resolve_journal_members_or_register_movements() {
    let fields = format!(
        "<Documents>{MEMBER}<r:Item t:type='r:MDObjectRef'>AccumulationRegister.Stock</r:Item>
        <r:Item t:type='r:MDObjectRef'>Document.ΟΣ</r:Item>
        <r:Item t:type='r:MDObjectRef'>Document.Ος</r:Item></Documents>
        <RegisteredDocuments>{MEMBER}</RegisteredDocuments>
        <RegisterRecords><r:Item t:type='r:MDObjectRef'>AccumulationRegister.Stock</r:Item></RegisterRecords>"
    );
    let dir = sample(
        "Sequence",
        &fields,
        "<AccumulationRegister>Stock</AccumulationRegister><Document>ΟΣ</Document>",
    );
    let src = dir.0.join("src");
    fs::create_dir_all(src.join("AccumulationRegisters")).unwrap();
    fs::write(
        src.join("AccumulationRegisters/Stock.xml"),
        descriptor("AccumulationRegister", "Stock", "", ""),
    )
    .unwrap();
    fs::write(
        src.join("Documents/ΟΣ.xml"),
        descriptor("Document", "ΟΣ", "", ""),
    )
    .unwrap();
    let id = "sequence:Log";
    let sheet = read_sheet(&dir, id);
    let rows = &property(&sheet, "Documents")["value"]["fields"];
    assert_eq!(rows[0]["presentation"]["target"], "document:Order");
    for row in &rows.as_array().unwrap()[1..] {
        assert_raw(row);
    }
    assert_raw(property(&sheet, "RegisteredDocuments"));
    let registers = &property(&sheet, "RegisterRecords")["value"]["fields"];
    assert_eq!(
        registers[0]["presentation"]["target"],
        "accumulation-register:Stock"
    );
    super::make_extension(&dir);
    assert_raw(property(&read_sheet(&dir, id), "Documents"));
}
