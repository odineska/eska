//! A journal column maps at most one attribute per registered document.
use super::{
    Client, TestDir, assert_raw, context, descriptor, inspect, json, property, read_sheet,
};
use std::fs;

const ID: &str = "document-journal:Log/column:Company";
const OTHER: &str = "document-journal:OtherLog/column:Company";
const FILE: &str = "src/DocumentJournals/Log.xml";
const ORDER: &str = "<r:Item t:type='r:MDObjectRef'>Document.Order</r:Item>";
const RECEIPT: &str = "<r:Item t:type='r:MDObjectRef'>Document.Receipt</r:Item>";
const ORDER_ATTRIBUTE: &str =
    "<r:Item t:type='r:MDObjectRef'>Document.Order.Attribute.Company</r:Item>";
const RECEIPT_ATTRIBUTE: &str =
    "<r:Item t:type='r:MDObjectRef'>Document.Receipt.Attribute.Company</r:Item>";
const OUTSIDE_ATTRIBUTE: &str =
    "<r:Item t:type='r:MDObjectRef'>Document.Outside.Attribute.Company</r:Item>";

fn column(name: &str, properties: &str, uuid: &str) -> String {
    format!(
        "<Column uuid='{uuid}'><Properties><Name>{name}</Name>{properties}</Properties></Column>"
    )
}

fn fixture(registered: &str, properties: &str, extra: &str) -> TestDir {
    let dir = TestDir::new();
    fs::write(
        dir.0.join("eska.toml"),
        "[project]\ntype='configuration'\n[build]\nplatform_version='8.3.27.2342'\n",
    )
    .unwrap();
    let declarations = "<DocumentJournal>Log</DocumentJournal><DocumentJournal>OtherLog</DocumentJournal><Document>Order</Document><Document>Receipt</Document><Document>Outside</Document>";
    let children = format!(
        "{}{extra}",
        column(
            "Company",
            properties,
            "22222222-2222-4222-8222-222222222222"
        )
    );
    let other = column(
        "Company",
        &format!("<References>{RECEIPT_ATTRIBUTE}</References>"),
        "33333333-3333-4333-8333-333333333333",
    );
    let fields = "<Attribute uuid='44444444-4444-4444-8444-444444444444'><Properties><Name>Company</Name><Synonym><v:item><v:lang>ru</v:lang><v:content>Организация</v:content></v:item><v:item><v:lang>en</v:lang><v:content>Company</v:content></v:item></Synonym></Properties></Attribute><Attribute uuid='55555555-5555-4555-8555-555555555555'><Properties><Name>Supplier</Name></Properties></Attribute>";
    for (name, xml) in [
        (
            "src/Configuration.xml",
            descriptor("Configuration", "Sample", "", declarations),
        ),
        (
            FILE,
            descriptor("DocumentJournal", "Log", registered, &children),
        ),
        (
            "src/DocumentJournals/OtherLog.xml",
            descriptor(
                "DocumentJournal",
                "OtherLog",
                &format!("<RegisteredDocuments>{RECEIPT}</RegisteredDocuments>"),
                &other,
            ),
        ),
        (
            "src/Documents/Order.xml",
            descriptor("Document", "Order", "", fields),
        ),
        (
            "src/Documents/Receipt.xml",
            descriptor("Document", "Receipt", "", fields),
        ),
        (
            "src/Documents/Outside.xml",
            descriptor("Document", "Outside", "", fields),
        ),
    ] {
        let path = dir.0.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(
            path,
            xml.replacen("<MetaDataObject ", "<MetaDataObject version='2.20' ", 1),
        )
        .unwrap();
    }
    dir
}

fn registered() -> String {
    format!("<RegisteredDocuments>{ORDER}{RECEIPT}</RegisteredDocuments>")
}

#[test]
fn exact_parent_and_fields_match_cli_tools_rpc_in_both_locales() {
    let list = format!("<References>{ORDER_ATTRIBUTE}{RECEIPT_ATTRIBUTE}</References>");
    let dir = fixture(&registered(), &list, "");
    let before = super::super::bytes(&dir.0);
    let xml = fs::read_to_string(dir.0.join(FILE)).unwrap();
    for locale in ["ru-RU", "en-US"] {
        let result = inspect(&dir, ID, locale, false);
        assert_eq!(inspect(&dir, ID, locale, true), result);
        let mut client = Client::new(locale);
        client.ok("initialize",json!({"apiVersion":{"major":1,"minor":138},"client":{"name":"journal-column","version":"1"},"locale":locale,"allowPropertyEdits":true}));
        let open = client.open(&dir.0);
        let request = || context(&open, json!({"objectId":ID}));
        let sheet = client.ok("metadata/properties", request());
        let value = property(&sheet, "References");
        assert_eq!(value, property(&result, "References"));
        let range: std::ops::Range<usize> = serde_json::from_value(value["range"].clone()).unwrap();
        assert_eq!(&xml[range], list);
        let rows = value["value"]["fields"].as_array().unwrap();
        assert_eq!(rows.len(), 2);
        for (row, target) in rows.iter().zip([
            "document:Order/attribute:Company",
            "document:Receipt/attribute:Company",
        ]) {
            assert_eq!(row["presentation"]["target"], target);
            assert_eq!(row["presentation"]["status"], "resolved");
            assert_eq!(
                row["presentation"]["caption"],
                json!({"ru-RU":"Организация","en-US":"Company"})
            );
            let reveal = client.ok(
                "metadata/reveal",
                context(&open, json!({"objectId":target})),
            );
            assert_eq!(
                reveal["ancestry"].as_array().unwrap().last().unwrap()["objectId"],
                target
            );
        }
        let editing = client.ok("metadata/propertyEditing", request());
        let mut expected = context(&open, result["editing"].clone());
        expected["eventSequence"] = json!("0");
        assert_eq!(editing, expected);
        let other = client.ok(
            "metadata/properties",
            context(&open, json!({"objectId":OTHER})),
        );
        let row = &property(&other, "References")["value"]["fields"][0];
        assert_eq!(
            row["presentation"]["target"],
            "document:Receipt/attribute:Company"
        );
        client.finish();
        assert_eq!(super::super::bytes(&dir.0), before);
    }
}

#[test]
fn omitted_documents_are_valid_but_duplicate_and_unregistered_rows_are_raw() {
    let dir = fixture(
        &registered(),
        &format!("<References>{ORDER_ATTRIBUTE}</References>"),
        "",
    );
    let sheet = read_sheet(&dir, ID);
    assert_eq!(
        property(&sheet, "References")["value"]["fields"][0]["presentation"]["target"],
        "document:Order/attribute:Company"
    );
    let duplicate = ORDER_ATTRIBUTE.replace(".Company</", ".Supplier</");
    let list = format!(
        "<References>{ORDER_ATTRIBUTE}{duplicate}{RECEIPT_ATTRIBUTE}{OUTSIDE_ATTRIBUTE}</References>"
    );
    let dir = fixture(&registered(), &list, "");
    let sheet = read_sheet(&dir, ID);
    let rows = property(&sheet, "References")["value"]["fields"]
        .as_array()
        .unwrap();
    assert_raw(&rows[0]);
    assert_raw(&rows[1]);
    assert_raw(&rows[3]);
    assert_eq!(
        rows[2]["presentation"]["target"],
        "document:Receipt/attribute:Company"
    );
    let cli = inspect(&dir, ID, "en-US", false);
    assert_eq!(property(&cli, "References"), property(&sheet, "References"));
}

#[test]
fn malformed_references_and_registration_cannot_be_navigated() {
    let list = format!("<References>{ORDER_ATTRIBUTE}</References>");
    for props in [
        list.repeat(2),
        format!("<Wrapper>{list}</Wrapper>"),
        list.replace("<References>", "<References custom='1'>"),
        format!(
            "<References>{}</References>",
            ORDER_ATTRIBUTE.replace("t:type='r:MDObjectRef'", "")
        ),
        format!(
            "<References>{}</References>",
            ORDER_ATTRIBUTE.replace(
                ".Attribute.Company",
                ".TabularSection.Items.Attribute.Company"
            )
        ),
        format!(
            "<References>{ORDER_ATTRIBUTE}{}</References>",
            "<r:Item/>".repeat(1024)
        ),
    ] {
        let dir = fixture(&registered(), &props, "");
        let sheet = read_sheet(&dir, ID);
        for p in sheet["properties"].as_array().unwrap() {
            assert_raw(p);
        }
    }
    let reg = registered();
    for invalid in [
        reg.repeat(2),
        reg.replace("<RegisteredDocuments>", "<RegisteredDocuments custom='1'>"),
        format!("<RegisteredDocuments>{ORDER}{ORDER}</RegisteredDocuments>"),
        format!(
            "<RegisteredDocuments>{ORDER}<r:Item>Document.Receipt</r:Item></RegisteredDocuments>"
        ),
    ] {
        let dir = fixture(&invalid, &list, "");
        assert_raw(property(&read_sheet(&dir, ID), "References"));
    }
}

#[test]
fn ambiguous_column_and_missing_target_and_extension_are_not_links() {
    let list = format!("<References>{ORDER_ATTRIBUTE}</References>");
    let extra = column("company", &list, "66666666-6666-4666-8666-666666666666");
    let dir = fixture(&registered(), &list, &extra);
    assert_raw(property(&read_sheet(&dir, ID), "References"));
    let dir = fixture(&registered(), &list, "");
    fs::write(dir.0.join("src/Documents/Order.xml"), "<broken").unwrap();
    let sheet = read_sheet(&dir, ID);
    let row = &property(&sheet, "References")["value"]["fields"][0];
    assert_eq!(row["presentation"]["status"], "unavailable");
    assert!(row["presentation"].get("target").is_none());
    let dir = fixture(&registered(), &list, "");
    super::make_extension(&dir);
    assert_raw(property(&read_sheet(&dir, ID), "References"));
}

#[test]
fn changed_registration_never_keeps_stale_column_links() {
    let list = format!("<References>{ORDER_ATTRIBUTE}</References>");
    let dir = fixture(&registered(), &list, "");
    let mut client = Client::new("en-US");
    client.ok("initialize",json!({"apiVersion":{"major":1,"minor":138},"client":{"name":"journal-column-stale","version":"1"},"locale":"en-US"}));
    let open = client.open(&dir.0);
    let request = || context(&open, json!({"objectId":ID}));
    let sheet = client.ok("metadata/properties", request());
    assert_eq!(
        property(&sheet, "References")["value"]["fields"][0]["presentation"]["target"],
        "document:Order/attribute:Company"
    );
    let file = dir.0.join(FILE);
    let xml = fs::read_to_string(&file).unwrap();
    fs::write(file, xml.replace(ORDER, "")).unwrap();
    let reply = client.request("metadata/properties", request());
    if let Some(result) = reply.get("result") {
        assert_raw(property(result, "References"));
    } else {
        assert!(reply.get("error").is_some(), "{reply}");
    }
    client.finish();
    assert_raw(property(&read_sheet(&dir, ID), "References"));
}
